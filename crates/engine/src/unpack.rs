//! Unpacking the pictures a file left packed (see [`crate::raster::Raster::packed`]) on worker
//! threads: ahead of need, as the project opens, or at once when one is wanted on the screen and
//! isn't ready (a clear picture of its size shows in its place meanwhile).
//!
//! The pictures count against a budget of memory (set from the device's: see [`set_budget`]),
//! packed and unpacked: the packed bytes stay (nothing else holds them), so the unpacked pictures
//! have what is left ([`limit`], never under [`LEAST_UNPACKED`]). Past it, those not drawn in the
//! frame shown now are let go of, the least recently read first, until they take half of it;
//! they stay packed, so they are unpacked again when next wanted, nothing of them lost.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError, Weak};

use crate::raster::{Packed, Raster};

/// The most the pictures unpacked may take (bytes), on a device with memory to spare.
pub const MOST_BUDGET: u64 = 1_000_000_000;

/// The least the unpacked pictures are given, however much the packed ones take (a few whole
/// pictures).
pub const LEAST_UNPACKED: u64 = 64 << 20;

static BUDGET: AtomicU64 = AtomicU64::new(MOST_BUDGET);

/// The bytes the packed pictures alive hold.
static PACKED: AtomicU64 = AtomicU64::new(0);

/// The frame clock: moved on as each frame is drawn (see [`next_frame`]); the pictures drawn in
/// the frame shown now are stamped with it.
static NOW: AtomicU64 = AtomicU64::new(1);

/// The clock each read of a packed picture is stamped with (the least recently read go first).
static TICK: AtomicU64 = AtomicU64::new(1);

/// How often unpacking was refused for want of memory.
static REFUSED: AtomicU64 = AtomicU64::new(0);

/// How many pictures have been let go of to keep within the budget.
static LET_GO: AtomicU64 = AtomicU64::new(0);

/// The pictures unpacked, as they came (each looked at again when the budget is passed), and the
/// bytes they took then.
#[derive(Default)]
struct Held {
    list: Vec<Weak<Packed>>,
    bytes: u64,
}

fn held() -> std::sync::MutexGuard<'static, Held> {
    static HELD: OnceLock<Mutex<Held>> = OnceLock::new();
    HELD.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner)
}

/// The bytes the pictures may take from now on, packed and unpacked (letting go of what is past
/// it now).
pub fn set_budget(bytes: u64) {
    BUDGET.store(bytes, Ordering::Relaxed);
    let limit = limit();
    let mut h = held();
    if h.bytes > limit {
        let_go_down_to(&mut h, limit / 2, false);
    }
}

/// The bytes the pictures may take, packed and unpacked.
pub fn budget() -> u64 {
    BUDGET.load(Ordering::Relaxed)
}

/// The bytes the packed pictures alive hold.
pub fn packed_bytes() -> u64 {
    PACKED.load(Ordering::Relaxed)
}

/// The bytes the unpacked pictures may take: the budget less what the packed ones hold, at least
/// [`LEAST_UNPACKED`] (or the whole budget, if it is less).
pub fn limit() -> u64 {
    let budget = budget();
    budget.saturating_sub(packed_bytes()).max(budget.min(LEAST_UNPACKED))
}

pub(crate) fn packed_made(bytes: u64) {
    PACKED.fetch_add(bytes, Ordering::Relaxed);
}

pub(crate) fn packed_gone(bytes: u64) {
    // (each picture takes off what it put on: never below nothing)
    PACKED.fetch_sub(bytes, Ordering::Relaxed);
}

/// The bytes the pictures unpacked take now (each still unpacked counted once).
pub fn held_bytes() -> u64 {
    let mut h = held();
    sweep(&mut h);
    h.bytes
}

/// The bytes left for unpacking (see [`limit`]).
pub fn room() -> u64 {
    limit().saturating_sub(held_bytes())
}

/// The frame clock now (see [`next_frame`]).
pub fn now() -> u64 {
    NOW.load(Ordering::Relaxed)
}

/// The next stamp for a read.
pub(crate) fn tick() -> u64 {
    TICK.fetch_add(1, Ordering::Relaxed)
}

/// A frame is being drawn: the pictures read from now on are those it shows (never let go of
/// until another frame is drawn).
pub fn next_frame() {
    NOW.fetch_add(1, Ordering::Relaxed);
}

/// How often unpacking a picture was refused for want of memory so far (it showed clear, to be
/// tried again).
pub fn short_of_memory() -> u64 {
    REFUSED.load(Ordering::Relaxed)
}

/// How many pictures have been let go of to keep within the budget so far.
pub fn let_go_count() -> u64 {
    LET_GO.load(Ordering::Relaxed)
}

pub(crate) fn refused() {
    REFUSED.fetch_add(1, Ordering::Relaxed);
}

/// `p` was unpacked: counted, and past the budget the least recently drawn let go of (never `p`
/// itself: see [`Held::took`]).
pub(crate) fn unpacked(p: &Arc<Packed>) {
    held().took(p, limit());
}

impl Held {
    /// `p` was unpacked: counted, and past `limit` bytes the others not drawn in the frame shown
    /// now are let go of, the least recently read first, down to half of it. `p` itself stays
    /// until another's unpacking passes the limit: whoever unpacked it has its tiles in hand, so
    /// letting go of it now would free nothing, and is reading it. (Where the frame's own pictures
    /// fill the budget, as on a phone short of memory, it was let go of at once, and a picture read
    /// tile by tile was unpacked again for every tile: a symbol's frame drawn 289 times to find its
    /// box on a 1080 × 1080 canvas, the interface held for sixteen seconds.)
    fn took(&mut self, p: &Arc<Packed>, limit: u64) {
        self.list.push(Arc::downgrade(p));
        self.bytes += p.unpacked_bytes();
        if self.bytes > limit {
            let_go_but(self, limit / 2, false, Some(p));
        }
    }
}

/// Lets go of every picture unpacked but not drawn in the frame shown now (the system is short of
/// memory); the bytes they took.
pub fn let_go_unused() -> u64 {
    let mut h = held();
    let before = {
        sweep(&mut h);
        h.bytes
    };
    let_go_down_to(&mut h, 0, true);
    before.saturating_sub(h.bytes)
}

/// Lets go of every picture unpacked, those the frame shown now draws among them, and forgets
/// those waiting to be unpacked ahead of need (the app is out of sight: nothing is drawn, and each
/// is unpacked again when next shown); the bytes they took.
pub fn let_go_all() -> u64 {
    if let Ok(mut q) = pool().queue.lock() {
        q.forget_waiting();
    }
    // (a frame on: none counts as shown now)
    next_frame();
    let mut h = held();
    let before = {
        sweep(&mut h);
        h.bytes
    };
    let_go_down_to(&mut h, 0, true);
    before.saturating_sub(h.bytes)
}

/// Drops from the list what is gone or packed again (and anything listed twice), and counts the
/// bytes of the rest.
fn sweep(h: &mut Held) {
    let mut seen = HashSet::new();
    let mut bytes = 0;
    h.list.retain(|w| {
        let Some(p) = w.upgrade() else { return false };
        if !p.is_unpacked() || !seen.insert(Arc::as_ptr(&p)) {
            return false;
        }
        bytes += p.unpacked_bytes();
        true
    });
    h.bytes = bytes;
}

/// Lets go of pictures not drawn in the frame shown now, the least recently read first, until they
/// take `goal` bytes or none of those is left (`all`: every one of them, whatever they take).
fn let_go_down_to(h: &mut Held, goal: u64, all: bool) {
    let_go_but(h, goal, all, None);
}

/// As [`let_go_down_to`], picture `kept` staying whatever it takes.
fn let_go_but(h: &mut Held, goal: u64, all: bool, kept: Option<&Arc<Packed>>) {
    sweep(h);
    let now = now();
    let mut candidates: Vec<(u64, Arc<Packed>)> = h
        .list
        .iter()
        .filter_map(Weak::upgrade)
        .filter(|p| p.drawn() < now && !kept.is_some_and(|k| Arc::ptr_eq(k, p)))
        .map(|p| (p.used(), p))
        .collect();
    candidates.sort_by_key(|(used, _)| *used);
    for (_, p) in candidates {
        if !all && h.bytes <= goal {
            break;
        }
        let bytes = p.unpacked_bytes();
        if p.let_go() {
            h.bytes = h.bytes.saturating_sub(bytes);
            LET_GO.fetch_add(1, Ordering::Relaxed);
        }
    }
    sweep(h);
}

/// The most workers unpacking at once.
pub const MOST_WORKERS: usize = 8;

/// The pictures waiting, how many are being unpacked, and how many workers there are.
#[derive(Default)]
struct Queue {
    waiting: VecDeque<Arc<Packed>>,
    /// The pictures waiting or being unpacked, by where they are in memory: each is in line once
    /// (asked for again, it keeps its place; urgently, it moves to the front), and asked for after
    /// it was done (let go of since), it is lined up again.
    lined: HashSet<usize>,
    /// Those asked for last for the frames coming next while playing (see [`unpack_next`]).
    next: HashSet<usize>,
    /// The pictures being unpacked now, by where they are in memory.
    taken: HashSet<usize>,
    workers: usize,
}

/// Where picture `p` is in memory (the same while anything holds it).
fn spot(p: &Arc<Packed>) -> usize {
    Arc::as_ptr(p) as usize
}

impl Queue {
    /// Nothing waits any more: each is lined up again when next asked for. Only those being
    /// unpacked now stay marked as in line, whatever else was: one marked so that no worker has
    /// would never be unpacked, a clear picture in its place for good, and so would another picture
    /// made later where it was in memory (a project opened again). (Those waiting when the app went
    /// out of sight were left marked so, and its canvas went white until it was started again.)
    fn forget_waiting(&mut self) {
        self.waiting.clear();
        let Queue { lined, taken, .. } = self;
        lined.retain(|at| taken.contains(at));
    }

    /// `pictures` lined up before all others as [`unpack_next`] says: those it lined up before and
    /// aren't among them leave the line. How many are waiting after.
    fn line_up_next(&mut self, pictures: Vec<Arc<Packed>>) -> usize {
        let next: HashSet<usize> = pictures.iter().map(spot).collect();
        let before = std::mem::replace(&mut self.next, next);
        let Queue { waiting, lined, next, .. } = self;
        waiting.retain(|x| {
            let at = spot(x);
            let past = before.contains(&at) && !next.contains(&at);
            if past {
                lined.remove(&at);
            }
            !past
        });
        self.line_up(pictures, true)
    }

    /// `pictures` lined up as [`unpack_soon`] says, each once: those in line already keep their
    /// places, or (`urgent`) move to the front, in the order given; one being unpacked is left as
    /// it is. How many are waiting after.
    fn line_up(&mut self, pictures: Vec<Arc<Packed>>, urgent: bool) -> usize {
        let fresh = pictures.into_iter().filter(|x| !x.is_unpacked());
        if urgent {
            for x in fresh.collect::<Vec<_>>().into_iter().rev() {
                if self.lined.insert(spot(&x)) {
                    self.waiting.push_front(x);
                } else if let Some(at) = self.waiting.iter().position(|w| Arc::ptr_eq(w, &x))
                    && let Some(w) = self.waiting.remove(at)
                {
                    self.waiting.push_front(w);
                }
            }
        } else {
            for x in fresh {
                if self.lined.insert(spot(&x)) {
                    self.waiting.push_back(x);
                }
            }
        }
        self.waiting.len()
    }

    /// The next picture to unpack, counted as being unpacked.
    fn take(&mut self) -> Option<Arc<Packed>> {
        let x = self.waiting.pop_front()?;
        self.taken.insert(spot(&x));
        Some(x)
    }

    /// Picture `x` (taken) unpacked or left: out of line.
    fn done(&mut self, x: &Arc<Packed>) {
        self.lined.remove(&spot(x));
        self.taken.remove(&spot(x));
    }
}

struct Pool {
    queue: Mutex<Queue>,
    wake: Condvar,
}

fn pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(|| Pool { queue: Mutex::new(Queue::default()), wake: Condvar::new() })
}

/// Unpacks `pictures` on the workers, in order (`urgent`: before those already waiting); those
/// unpacked already are left out.
pub fn unpack_soon(pictures: Vec<Arc<Packed>>, urgent: bool) {
    lined_up(|q| q.line_up(pictures, urgent));
}

/// Has the workers unpack the pictures of the frames coming next while playing, the nearest first,
/// before any others; those asked for so before and not now leave the line (playing has moved past
/// them, or comes to them later). One unpacked already counts as read now, so it isn't let go of
/// before its frame comes, the nearest last.
pub fn unpack_next(pictures: Vec<Arc<Packed>>) {
    pictures.iter().rev().filter(|p| p.is_unpacked()).for_each(|p| p.mark_used());
    lined_up(|q| q.line_up_next(pictures));
}

/// Pictures put in line by `line_up`, which says how many wait then, with workers enough for them.
fn lined_up(line_up: impl FnOnce(&mut Queue) -> usize) {
    let p = pool();
    let Ok(mut q) = p.queue.lock() else { return };
    let waiting = line_up(&mut q);
    let wanted = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, MOST_WORKERS).min(waiting);
    while q.workers < wanted {
        let spawned = std::thread::Builder::new().name("unpack".into()).spawn(work);
        if spawned.is_err() {
            break;
        }
        q.workers += 1;
    }
    drop(q);
    p.wake.notify_all();
}

fn work() {
    let p = pool();
    loop {
        let next = {
            let Ok(mut q) = p.queue.lock() else { return };
            loop {
                if let Some(x) = q.take() {
                    break x;
                }
                q = match p.wake.wait(q) {
                    Ok(q) => q,
                    Err(_) => return,
                };
            }
        };
        // (one nothing holds but the queue any more isn't wanted: a symbol's picture of a frame
        // since left, a project closed)
        // (one whose unpacking panics is out of line all the same, and the worker goes on: else it
        // stayed marked as in line, clear for good, and the workers were one fewer)
        if Arc::strong_count(&next) > 1 {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Packed::unpack(&next)));
        }
        if let Ok(mut q) = p.queue.lock() {
            q.done(&next);
        }
        drop(next);
    }
}

/// Whether pictures wait to be unpacked or are being unpacked now (the screen is drawn again as
/// they come).
pub fn unpacking() -> bool {
    pool().queue.lock().is_ok_and(|q| !q.waiting.is_empty() || !q.taken.is_empty())
}

/// `pixels` when its pixels are there (kept until another frame is drawn); else a clear picture
/// of its size in its place (told apart as one, see [`Raster::is_placeholder`]: the canvas keeps
/// showing what it showed for the layer meanwhile), and it unpacked as soon as a worker is free
/// (drawing it can't wait).
pub fn ready_or_placeholder(pixels: &Raster) -> &Raster {
    if pixels.is_unpacked() {
        pixels.mark_drawn();
        return pixels;
    }
    if let Some(p) = pixels.packed_part() {
        unpack_soon(vec![p], true);
    }
    placeholder(pixels.width(), pixels.height())
}

/// `pixels`, unpacked now if they weren't (kept until another frame is drawn): for a frame that
/// shows whole or not at all.
pub fn ready_now(pixels: &Raster) -> &Raster {
    pixels.mark_drawn();
    if let Some(p) = pixels.packed_part() {
        Packed::unpack(&p);
    }
    pixels
}

/// Unpacks `pictures` on the workers (those waiting already go after them) and waits for them
/// all.
pub fn unpack_now(pictures: Vec<Arc<Packed>>) {
    let wanted: Vec<Arc<Packed>> = pictures.into_iter().filter(|p| !p.is_unpacked()).collect();
    unpack_soon(wanted.clone(), true);
    // (helping out on this thread: a picture the workers are on waits for them, under its lock)
    for p in wanted {
        Packed::unpack(&p);
    }
}

/// A clear picture of `width` × `height` standing in for one still packed (see
/// [`Raster::placeholder`]), made once a size and kept.
fn placeholder(width: u32, height: u32) -> &'static Raster {
    static MADE: OnceLock<Mutex<HashMap<(u32, u32), &'static Raster>>> = OnceLock::new();
    let made = MADE.get_or_init(Mutex::default);
    let Ok(mut m) = made.lock() else {
        static ONE: OnceLock<Raster> = OnceLock::new();
        return ONE.get_or_init(|| Raster::placeholder(1, 1));
    };
    m.entry((width, height)).or_insert_with(|| Box::leak(Box::new(Raster::placeholder(width, height))))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::raster::PackedSource;
    use crate::texture::{Texture, encode};

    /// A packed picture of `side`² pixels of grey `shade`.
    fn packed(side: u16, shade: u8) -> Raster {
        let px = [shade, shade, shade, 255].repeat(usize::from(side) * usize::from(side));
        let bytes = encode(&Texture { width: side, height: side, pixels: px }).unwrap();
        let source = PackedSource { bytes: Arc::new(bytes), at: (0, 0), area: (side.into(), side.into()) };
        Raster::packed(side.into(), side.into(), source)
    }

    /// A picture still packed shows a clear one of its size in its place, told apart as standing
    /// in (the canvas keeps what it showed for the layer meanwhile); once unpacked it shows
    /// itself. No picture of the project's is ever taken for one standing in.
    #[test]
    fn a_packed_picture_shows_a_stand_in_told_apart_until_it_is_unpacked() {
        let p = packed(64, 90);
        let shown = ready_or_placeholder(&p);
        assert!(shown.is_placeholder());
        assert_eq!((shown.width(), shown.height()), (64, 64));
        assert!(shown.read_rect(shown.bounds()).iter().all(|&v| v == 0));
        unpack_now(p.packed_part().into_iter().collect());
        let shown = ready_or_placeholder(&p);
        assert!(!shown.is_placeholder());
        assert_eq!(shown.pixel(10, 10), [90, 90, 90, 255]);
        let mut painted = Raster::new(64, 64);
        assert!(!painted.is_placeholder() && !p.is_placeholder());
        painted.paste(0, 0, 1, 1, &[1, 2, 3, 4]);
        assert!(!painted.is_placeholder());
        assert!(!ready_now(&packed(8, 1)).is_placeholder());
    }

    /// Past the budget, the pictures not drawn now are let go of, the least recently drawn first,
    /// down to half of it; the frame's own stay, and those let go read the same again.
    #[test]
    fn past_the_budget_the_least_recently_drawn_are_let_go_of_down_to_half() {
        let pictures: Vec<Raster> = (0..8u8).map(|k| packed(64, 20 * k + 10)).collect();
        let each = 64 * 64 * 4;
        let mut h = Held::default();
        // drawn in turn, one frame each: picture k last drawn at frame k
        for r in &pictures {
            next_frame();
            assert_eq!(r.pixel(1, 1)[3], 255);
            r.mark_drawn();
            h.list.push(Arc::downgrade(&r.packed_part().unwrap()));
        }
        sweep(&mut h);
        assert_eq!(h.bytes, 8 * each);
        // a budget of 6: down to 3, the oldest going first; the last drawn (this frame's) stays
        let_go_down_to(&mut h, 3 * each, false);
        let kept: Vec<bool> = pictures.iter().map(Raster::is_unpacked).collect();
        assert_eq!(kept, [false, false, false, false, false, true, true, true]);
        assert_eq!(h.bytes, 3 * each);
        // the frame shown now keeps its pictures whatever they take
        let_go_down_to(&mut h, 0, false);
        let kept: Vec<bool> = pictures.iter().map(Raster::is_unpacked).collect();
        assert_eq!(kept, [false, false, false, false, false, false, false, true]);
        // those let go read as they did (read, not drawn: they may go again, the least recently
        // read first)
        assert_eq!(pictures[0].pixel(5, 5), [10, 10, 10, 255]);
        assert_eq!(pictures[1].pixel(5, 5), [30, 30, 30, 255]);
        assert_eq!(pictures[2].pixel(5, 5), [50, 50, 50, 255]);
        // (listed again as they are unpacked again, as `unpacked` lists them)
        h.list.extend(pictures[..3].iter().map(|r| Arc::downgrade(&r.packed_part().unwrap())));
        let_go_down_to(&mut h, 3 * each, false);
        let kept: Vec<bool> = pictures.iter().map(Raster::is_unpacked).collect();
        assert_eq!(kept, [false, true, true, false, false, false, false, true]);
        assert_eq!(pictures[0].pixel(5, 5), [10, 10, 10, 255]);
        // drawn in a new frame: the others go, it stays
        next_frame();
        let _ = ready_or_placeholder(&pictures[0]);
        h.list.push(Arc::downgrade(&pictures[0].packed_part().unwrap()));
        let_go_down_to(&mut h, 0, true);
        let kept: Vec<bool> = pictures.iter().map(Raster::is_unpacked).collect();
        assert_eq!(kept, [true, false, false, false, false, false, false, false]);
        assert_eq!(h.bytes, each);
    }

    /// A picture asked for again while it waits (each frame drawn asks for those not ready yet,
    /// playing asks ahead) is in line once, holding it once: an urgent ask moves it to the front,
    /// one being unpacked isn't lined up again, and one asked for after it was done is.
    #[test]
    fn a_picture_asked_for_again_waits_in_line_once() {
        let pictures: Vec<Raster> = (0..3u8).map(|k| packed(16, k)).collect();
        let [a, b, c] = [0, 1, 2].map(|k| pictures[k].packed_part().unwrap());
        let order = |q: &Queue| -> Vec<usize> {
            q.waiting.iter().map(|w| [&a, &b, &c].iter().position(|x| Arc::ptr_eq(w, x)).unwrap()).collect()
        };
        let mut q = Queue::default();
        for _ in 0..100 {
            q.line_up(vec![a.clone()], false);
            q.line_up(vec![a.clone()], true);
        }
        eprintln!("asked for 200 times: {} waiting, held {} times", q.waiting.len(), Arc::strong_count(&a));
        // (held by its picture, here and once in line)
        assert_eq!((q.waiting.len(), Arc::strong_count(&a)), (1, 3));
        q.line_up(vec![b.clone(), c.clone(), b.clone()], false);
        assert_eq!(order(&q), [0, 1, 2]);
        // urgent: moved to the front in the order asked, none twice
        q.line_up(vec![c.clone(), b.clone(), c.clone()], true);
        assert_eq!(order(&q), [2, 1, 0]);
        // one being unpacked isn't lined up again; asked for once it is done, it is
        let taken = q.take().unwrap();
        assert!(Arc::ptr_eq(&taken, &c) && q.taken.len() == 1);
        q.line_up(vec![c.clone()], true);
        assert_eq!(order(&q), [1, 0]);
        q.done(&taken);
        drop(taken);
        assert!(q.taken.is_empty());
        q.line_up(vec![c.clone()], false);
        assert_eq!(order(&q), [1, 0, 2]);
        // out of sight: none waits, and each is in line again once asked for
        q.forget_waiting();
        assert!(q.waiting.is_empty());
        q.line_up(vec![a.clone(), c.clone()], false);
        assert_eq!(order(&q), [0, 2], "lined up again");
        // one marked as in line that no worker has (whatever left it so) is lined up again once the
        // app comes back; one being unpacked stays in line
        let held = q.take().unwrap();
        q.lined.insert(spot(&b));
        q.line_up(vec![b.clone()], false);
        assert_eq!(order(&q), [2], "b kept out of line");
        q.forget_waiting();
        q.line_up(vec![a.clone(), b.clone(), c.clone()], false);
        assert_eq!(order(&q), [1, 2], "a being unpacked, b and c lined up again");
        q.done(&held);
        // playing: the next frames' before the others, those played past gone from the line
        let mut q = Queue::default();
        q.line_up(vec![c.clone()], false);
        q.line_up_next(vec![a.clone(), b.clone()]);
        assert_eq!(order(&q), [0, 1, 2]);
        q.line_up_next(vec![b.clone()]);
        assert_eq!(order(&q), [1, 2]);
        q.line_up_next(vec![a.clone(), b.clone()]);
        assert_eq!(order(&q), [0, 1, 2], "come round to again");
        // (one unpacked already isn't lined up at all)
        let mut q = Queue::default();
        Packed::unpack(&a);
        assert_eq!(q.line_up(vec![a.clone(), b.clone()], true), 1);
    }

    /// Pictures asked for now are all unpacked when the call returns.
    #[test]
    fn pictures_asked_for_now_are_there_when_asked() {
        let pictures: Vec<Raster> = (0..6u8).map(|k| packed(100, k)).collect();
        unpack_now(pictures.iter().filter_map(Raster::packed_part).collect());
        assert!(pictures.iter().all(Raster::is_unpacked));
    }

    /// A picture drawn when read whose drawing reads other packed pictures (a symbol's frame, the
    /// pictures inside it) counts as read when it is done: past the budget the pictures it read go
    /// before it, and reading its tiles again doesn't draw it again. (Counted as read only as it
    /// began, it went first: laid over another tile by tile, a big rig's frame was drawn again
    /// for each tile and never finished.)
    #[test]
    fn a_picture_drawn_when_read_goes_after_the_pictures_its_drawing_read() {
        let inside: Vec<Raster> = (0..4u8).map(|k| packed(64, 30 * k + 10)).collect();
        let draws = Arc::new(AtomicU64::new(0));
        let drawn = {
            let (inside, draws) = (inside.clone(), Arc::clone(&draws));
            Raster::drawn_when_read(
                128,
                128,
                false,
                Arc::new(move |w: u32, h: u32| {
                    draws.fetch_add(1, Ordering::Relaxed);
                    let mut r = Raster::new(w, h);
                    let grey: u8 = inside.iter().map(|p| p.pixel(1, 1)[0] / 4).sum();
                    r.paste(0, 0, w, h, &[grey, 100, 50, 255].repeat((w * h) as usize));
                    r
                }),
            )
        };
        assert_eq!(drawn.pixel(5, 5), [54, 100, 50, 255]);
        assert_eq!(draws.load(Ordering::Relaxed), 1);
        let each = 64 * 64 * 4;
        let mut h = Held::default();
        h.list.extend(inside.iter().chain([&drawn]).map(|r| Arc::downgrade(&r.packed_part().unwrap())));
        sweep(&mut h);
        // (it takes four tiles, each picture it read one)
        assert_eq!(h.bytes, 8 * each);
        // room for five: the pictures its drawing read go, the oldest first; it stays
        let_go_down_to(&mut h, 5 * each, false);
        let kept: Vec<bool> = inside.iter().map(Raster::is_unpacked).collect();
        assert_eq!(kept, [false, false, false, true]);
        assert!(drawn.is_unpacked());
        // its tiles read again, one by one as laying it over another reads them: not drawn again
        let (cols, rows) = drawn.grid();
        for ty in 0..rows {
            for tx in 0..cols {
                assert!(drawn.tile(tx, ty).is_some());
            }
        }
        assert_eq!(draws.load(Ordering::Relaxed), 1);
    }

    /// A picture just unpacked stays though it alone is past the budget (as it stays where the
    /// frame's own pictures fill the budget, on a phone short of memory): whoever unpacked it
    /// reads it on, tile after tile, and its own unpacking letting go of it at once had every
    /// tile read unpack it again. The next picture unpacked lets go of it as of any other.
    #[test]
    fn a_picture_just_unpacked_stays_until_another_is() {
        let pictures: Vec<Raster> = (0..3u8).map(|k| packed(128, 60 * k + 20)).collect();
        let each = 128 * 128 * 4;
        // room for half a picture
        let limit = each / 2;
        let mut h = Held::default();
        let mut before: Option<Arc<Packed>> = None;
        for (k, r) in pictures.iter().enumerate() {
            let p = r.packed_part().unwrap();
            assert_eq!(r.pixel(3, 3)[3], 255);
            h.took(&p, limit);
            assert!(p.is_unpacked(), "picture {k} stays as it is unpacked");
            assert_eq!(h.bytes, each, "and alone: the one before it went");
            assert!(before.as_ref().is_none_or(|b| !b.is_unpacked()));
            // read on, tile by tile: its tiles are there
            let (cols, rows) = r.grid();
            let tiles =
                (0..rows).flat_map(|ty| (0..cols).map(move |tx| (tx, ty))).filter(|&(tx, ty)| r.tile(tx, ty).is_some());
            assert_eq!(tiles.count(), 4);
            assert!(p.is_unpacked());
            before = Some(p);
        }
        // let go of like any other when the memory is wanted
        let_go_down_to(&mut h, 0, true);
        assert!(pictures.iter().all(|r| !r.is_unpacked()) && h.bytes == 0);
        assert_eq!(pictures[0].pixel(3, 3), [20, 20, 20, 255]);
    }
}
