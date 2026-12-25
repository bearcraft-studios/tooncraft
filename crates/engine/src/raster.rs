//! A pixel layer's picture: premultiplied RGBA bytes in square tiles, only the painted ones kept.
//!
//! Tiles are shared between copies (an undo step, a duplicated drawing) and copied on the first
//! change. Each change stamps the tile with a new version, unique across the process, so the
//! renderer can tell which tiles to send to the GPU again without keeping them itself.
//!
//! A picture read from a file can stay packed as the file has it until its pixels are first wanted
//! (see [`Raster::packed`]): its copies share it, so it is unpacked once for all of them, and its
//! packed bytes stay with it, so nothing of it is lost however it is unpacked (or if it can't be).
//! Unpacked, its pixels count against the budget of [`crate::unpack`], which lets go of them again
//! (the least recently drawn first) when the pictures unpacked take more than it.
//!
//! An undo step's pictures can be moved out of memory into files of their own (see
//! [`Raster::stored`]): kept packed the same way, read back from the file when next wanted, the file
//! removed when the last copy of the picture goes.
//!
//! Most of a picture's tiles lie on the canvas, but some may lie past it (a moved selection
//! dropped past the page, a file's picture reaching past it, a stroke on a layer moved away from
//! the page): those are kept apart, by their column and row (see [`Beyond`]), within
//! [`Raster::reach`], which grows as pixels are laid farther, within caps (see
//! [`Raster::reach_over`]). What only works on the canvas (a fill, an export) never sees them;
//! what moves the picture (its layer's transform, an effect, a save) does.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use crate::geom::IRect;

/// A tile's side in pixels.
pub const TILE: u32 = 64;
/// Bytes in a tile.
pub const TILE_BYTES: usize = (TILE * TILE * 4) as usize;

static NEXT_VERSION: AtomicU64 = AtomicU64::new(1);

/// The stamp of a clear picture standing in for one still packed (see [`Raster::placeholder`]):
/// never a version's.
pub const PLACEHOLDER_STAMP: u64 = u64::MAX;

/// A new version stamp, never 0 (0 stands for "no tile").
pub fn next_version() -> u64 {
    NEXT_VERSION.fetch_add(1, Ordering::Relaxed)
}

/// One tile: `TILE` × `TILE` premultiplied RGBA pixels, row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub px: Box<[u8]>,
    /// Stamped on every change (see [`next_version`]).
    pub version: u64,
}

impl Tile {
    pub fn transparent() -> Tile {
        Tile { px: vec![0; TILE_BYTES].into_boxed_slice(), version: next_version() }
    }

    /// Whether every pixel is fully transparent.
    pub fn is_clear(&self) -> bool {
        self.px.as_chunks::<4>().0.iter().all(|p| p[3] == 0)
    }
}

/// `v` rounded half away from zero and kept within 0 to 255: what `v.round().clamp(0.0, 255.0)
/// as u8` gives (NaN 0), without the slow rounding call. The whole part is cut off (negative and
/// NaN give 0, too large saturates), then one added when the rest is a half or more: for a value
/// under 2^24 that rest is exact, and past 255 either way gives 255.
#[inline]
pub fn round_u8(v: f32) -> u8 {
    let whole = v as u32;
    let up = u32::from(v - whole as f32 >= 0.5);
    whole.saturating_add(up).min(255) as u8
}

/// `top`'s pixels laid over `under`'s (premultiplied, one tile's or a row's) at `opacity` (0 to
/// 1), each channel the upper's at the opacity and the lower's at what the upper leaves, rounded:
/// an opaque pixel at full strength is the upper's own and a clear one leaves the lower's (the
/// same sums, done quicker).
#[inline]
pub fn lay_pixels_over(under: &mut [u8], top: &[u8], opacity: f32) {
    let full = opacity >= 1.0;
    for (d, s) in under.as_chunks_mut::<4>().0.iter_mut().zip(top.as_chunks::<4>().0) {
        if full && s[3] == 255 {
            *d = *s;
            continue;
        }
        if *s == [0; 4] {
            continue;
        }
        let keep = 1.0 - f32::from(s[3]) / 255.0 * opacity;
        for (d, s) in d.iter_mut().zip(s) {
            *d = round_u8(f32::from(*s) * opacity + f32::from(*d) * keep);
        }
    }
}

type Tiles = Arc<Vec<Option<Arc<Tile>>>>;

/// A picture's pixels read by place (see [`Raster::reader`]).
pub struct Reader {
    tiles: Tiles,
    beyond: Option<Beyond>,
    cols: u32,
    rows: u32,
}

impl Reader {
    /// The pixel at `x`, `y` (premultiplied; past the canvas as far as the picture holds pixels
    /// there), clear where nothing is.
    #[inline]
    pub fn at(&self, x: i64, y: i64) -> [u8; 4] {
        let t = i64::from(TILE);
        let (gw, gh) = (i64::from(self.cols) * t, i64::from(self.rows) * t);
        let read = |tile: Option<&Arc<Tile>>, at: usize| match tile.and_then(|t| t.px.get(at..at + 4)) {
            Some(&[r, g, b, a]) => [r, g, b, a],
            _ => [0; 4],
        };
        let at = ((y.rem_euclid(t) * t + x.rem_euclid(t)) * 4) as usize;
        if x < 0 || y < 0 || x >= gw || y >= gh {
            let (Some(b), Ok(_), Ok(_)) = (self.beyond.as_ref(), i32::try_from(x), i32::try_from(y)) else {
                return [0; 4];
            };
            return read(b.get(&(x.div_euclid(t) as i32, y.div_euclid(t) as i32)), at);
        }
        let i = ((y / t) * i64::from(self.cols) + x / t) as usize;
        read(self.tiles.get(i).and_then(Option::as_ref), at)
    }
}

/// The tiles painted past the canvas's grid, by their column and row (either may be negative).
pub type Beyond = Arc<std::collections::BTreeMap<(i32, i32), Arc<Tile>>>;

/// The most pixels a picture's reach takes from its size alone, past the canvas included (see
/// [`reach_of`]): what builds before [`MOST_REACH_PIXELS`] read back of a saved picture.
pub const MOST_CONTENT_PIXELS: u64 = 4096 * 4096;

/// How far past a canvas of `width` × `height` a picture's pixels may lie (see [`Raster::reach`]):
/// the canvas grown by as much on every side as keeps the whole within [`MOST_CONTENT_PIXELS`].
pub fn reach_of(width: u32, height: u32) -> IRect {
    let (w, h) = (f64::from(width), f64::from(height));
    let most = MOST_CONTENT_PIXELS as f64;
    // (w + 2m)(h + 2m) = most, for m
    let m = if w * h >= most { 0.0 } else { ((w - h).hypot(2.0 * most.sqrt()) - (w + h)) / 4.0 };
    let m = (m.floor().max(0.0) as i32).min(1 << 20);
    let (x1, y1) = (i32::try_from(width).unwrap_or(i32::MAX), i32::try_from(height).unwrap_or(i32::MAX));
    IRect::new(-m, -m, x1.saturating_add(m), y1.saturating_add(m))
}

/// The most pixels a picture's reach may take once pixels laid farther than its canvas gives (a
/// stroke on a layer moved, turned or scaled away from the page, a picture dropped or read past
/// it) have made it reach farther (see [`Raster::reach_over`]): 6144², 144 MiB painted whole, on
/// the processor and in the GPU's texture alike.
pub const MOST_REACH_PIXELS: u64 = 6144 * 6144;

/// The longest side a picture's reach may take (see [`Raster::reach_over`]): what the GPUs the app
/// runs on take as one texture, so that a picture painted all over its reach still shows whole.
pub const MOST_REACH_SIDE: u32 = 8192;

/// The farthest any reach of a picture of `width` × `height` may go (see [`Raster::reach_over`]):
/// a reach holds the canvas's tiles and is at most [`MOST_REACH_SIDE`] a side.
pub fn farthest_reach(width: u32, height: u32) -> IRect {
    let side = MOST_REACH_SIDE as i32;
    let grid = |v: u32| i32::try_from(v.max(1).div_ceil(TILE) * TILE).unwrap_or(i32::MAX);
    let (gw, gh) = (grid(width), grid(height));
    IRect::new(gw.min(side) - side, gh.min(side) - side, gw.max(side), gh.max(side)).union(reach_of(width, height))
}

/// `r` grown out to whole tiles (its corners kept within ±2^28).
fn whole_tiles(r: IRect) -> IRect {
    if r.is_empty() {
        return r;
    }
    let t = TILE as i32;
    let far = 1 << 28;
    let down = |v: i32| v.clamp(-far, far).div_euclid(t) * t;
    let up = |v: i32| {
        let v = v.clamp(-far, far);
        (v.div_euclid(t) + i32::from(v.rem_euclid(t) != 0)) * t
    };
    IRect::new(down(r.x0), down(r.y0), up(r.x1), up(r.y1))
}

/// Whether a reach of `r` keeps within [`MOST_REACH_SIDE`] and [`MOST_REACH_PIXELS`].
fn within_caps(r: IRect) -> bool {
    let (w, h) = (u64::from(r.width()), u64::from(r.height()));
    w <= u64::from(MOST_REACH_SIDE) && h <= u64::from(MOST_REACH_SIDE) && w * h <= MOST_REACH_PIXELS
}

/// The reach of whole tiles holding `keep` that goes farthest toward `goal` (whole tiles holding
/// `keep`) within the caps: all of it when that fits, else each side moved the same share of its
/// way there, as far as fits (`keep` itself when that doesn't).
fn grown_toward(keep: IRect, goal: IRect) -> IRect {
    if within_caps(goal) {
        return goal;
    }
    let t = i64::from(TILE);
    let tiles = |a: i32, b: i32| (i64::from(b) - i64::from(a)) / t;
    let gaps = [tiles(goal.x0, keep.x0), tiles(goal.y0, keep.y0), tiles(keep.x1, goal.x1), tiles(keep.y1, goal.y1)];
    let at = |share: f64| {
        let [l, u, r, d] = gaps.map(|g| ((g.max(0) as f64 * share).floor() as i64 * t) as i32);
        IRect::new(keep.x0 - l, keep.y0 - u, keep.x1 + r, keep.y1 + d)
    };
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if within_caps(at(mid)) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    at(lo)
}

/// Where a stroke on a canvas of `width` × `height` may paint: the canvas grown by a quarter of its
/// width left and right and a quarter of its height above and below (about 2.25 times its area),
/// within [`reach_of`]. What a stroke lays past the page is kept that far, so a line drawn on past
/// the edge isn't cut there, while a giant brush lays no more than that past it.
pub fn stroke_area(width: u32, height: u32) -> IRect {
    quarter_round(width, height).intersect(reach_of(width, height))
}

/// A canvas of `width` × `height` grown by a quarter of its width left and right and a quarter of
/// its height above and below, however large (see [`stroke_area`], which keeps it within the
/// picture's reach).
pub fn quarter_round(width: u32, height: u32) -> IRect {
    let side = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
    let (mx, my) = (side(width / 4), side(height / 4));
    let (x1, y1) = (side(width), side(height));
    IRect::new(-mx, -my, x1.saturating_add(mx), y1.saturating_add(my))
}

/// A tile's rectangle in pixels.
pub fn tile_rect(tx: i32, ty: i32) -> IRect {
    let t = TILE as i32;
    IRect::new(tx.saturating_mul(t), ty.saturating_mul(t), tx.saturating_mul(t) + t, ty.saturating_mul(t) + t)
}

/// The tiles `rect` touches, as (column, row), either negative.
pub fn tiles_over(rect: IRect) -> impl Iterator<Item = (i32, i32)> {
    let t = TILE as i32;
    let (x0, y0) = (rect.x0.div_euclid(t), rect.y0.div_euclid(t));
    let (x1, y1) =
        if rect.is_empty() { (x0, y0) } else { ((rect.x1 - 1).div_euclid(t) + 1, (rect.y1 - 1).div_euclid(t) + 1) };
    (y0..y1).flat_map(move |ty| (x0..x1).map(move |tx| (tx, ty)))
}

/// The box round `tile`'s pixels with any alpha, in its own pixels (`[x0, y0, x1, y1)`).
fn ink_box(tile: &Tile) -> Option<(i32, i32, i32, i32)> {
    let mut b: Option<(usize, usize, usize, usize)> = None;
    for (y, row) in tile.px.as_chunks::<{ (TILE * 4) as usize }>().0.iter().enumerate() {
        let row = row.as_chunks::<4>().0;
        let (Some(first), Some(last)) = (row.iter().position(|p| p[3] > 0), row.iter().rposition(|p| p[3] > 0)) else {
            continue;
        };
        b = Some(match b {
            None => (first, y, last, y),
            Some((x0, y0, x1, _)) => (x0.min(first), y0, x1.max(last), y),
        });
    }
    b.map(|(x0, y0, x1, y1)| (x0 as i32, y0 as i32, x1 as i32 + 1, y1 as i32 + 1))
}

/// A picture's tiles as read: its own, or those its packed picture holds (kept for as long as
/// they are read, however soon the picture lets go of them).
enum TilesRef<'a> {
    Own(&'a Tiles),
    Held(Tiles),
}

impl std::ops::Deref for TilesRef<'_> {
    type Target = Vec<Option<Arc<Tile>>>;

    fn deref(&self) -> &Self::Target {
        match self {
            TilesRef::Own(t) => t,
            TilesRef::Held(t) => t,
        }
    }
}

/// Where a packed picture's pixels come from: a file's picture container (`bytes`), whose top
/// left `area` lands with its top left at `at`, its colours in the file's order (blue, green, red).
#[derive(Clone, Debug)]
pub struct PackedSource {
    /// (as read: a large picture's bytes are never copied to be shared)
    pub bytes: Arc<Vec<u8>>,
    pub at: (i32, i32),
    pub area: (u32, u32),
}

/// What a picture drawn when wanted is drawn with: its width and height in, the picture out.
pub type Draw = Arc<dyn Fn(u32, u32) -> Raster + Send + Sync>;

/// Where a packed picture's pixels come from.
enum Source {
    /// A file's picture container.
    File(PackedSource),
    /// Drawn when wanted (a vector layer's art: see [`Raster::drawn`]).
    Drawn(Draw),
    /// A picture container in a file of its own (see [`Raster::stored`]).
    Stored(Stored),
}

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Source::File(s) => s.fmt(f),
            Source::Drawn(_) => f.write_str("Drawn"),
            Source::Stored(s) => s.fmt(f),
        }
    }
}

/// A picture's pixels moved out of memory into a file of their own: the file, its size, and where
/// its container's area lands (as a file's picture's: its colours in the file's order). The file is
/// removed when the last copy of the picture goes.
#[derive(Debug)]
struct Stored {
    path: std::path::PathBuf,
    bytes: u64,
    at: (i32, i32),
    area: (u32, u32),
}

impl Drop for Stored {
    fn drop(&mut self) {
        STORED.fetch_sub(self.bytes, Ordering::Relaxed);
        // (gone already, with the cache: nothing to do)
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The bytes of the files pictures were moved out of memory into, still kept.
static STORED: AtomicU64 = AtomicU64::new(0);

/// The bytes of the files pictures were moved out of memory into, still kept (see
/// [`Raster::stored`]).
pub fn stored_bytes() -> u64 {
    STORED.load(Ordering::Relaxed)
}

/// How many pictures moved out of memory couldn't be read back (their files gone).
static STORED_LOST: AtomicU64 = AtomicU64::new(0);

/// How many pictures moved out of memory couldn't be read back (their files gone): they read clear.
pub fn stored_lost() -> u64 {
    STORED_LOST.load(Ordering::Relaxed)
}

/// Whether a container's area of `area` with its top left at `at` reaches past a canvas of `size`.
fn reaches_past_canvas(at: (i32, i32), area: (u32, u32), size: (u32, u32)) -> bool {
    let (w, h) = (i64::from(area.0), i64::from(area.1));
    let (x, y) = (i64::from(at.0), i64::from(at.1));
    x < 0 || y < 0 || x + w > i64::from(size.0) || y + h > i64::from(size.1)
}

/// A picture still packed (or drawn when wanted): its tiles while unpacked (shared by every copy
/// of the picture).
#[derive(Debug)]
pub struct Packed {
    /// Its tiles while unpacked, and those past the canvas.
    tiles: Mutex<Option<(Tiles, Option<Beyond>)>>,
    /// Whether `tiles` holds them (looked at without the lock).
    unpacked: AtomicBool,
    /// The bytes its painted tiles took when last unpacked.
    held: AtomicU64,
    /// When it was last read (see [`crate::unpack::tick`]).
    used: AtomicU64,
    /// The frame it was last drawn in (see [`crate::unpack::now`]).
    drawn: AtomicU64,
    /// Its own number (see [`NEXT_PACKED`]).
    id: u64,
    source: Source,
    size: (u32, u32),
    /// Whether its pixels reach past the canvas (known without unpacking it).
    reaches_past: bool,
    /// How far its pixels may lie when that is farther than its size gives (the reach of the
    /// picture it stands for: see [`Raster::reach_over`]): what it unpacks is laid within it.
    window: Option<IRect>,
    /// Drawn only when its pixels are read for themselves (a symbol's frame: see
    /// [`Raster::drawn_when_read`]), never to be compared or looked over.
    aside: bool,
}

static UNPACKED: AtomicU64 = AtomicU64::new(0);

/// Each packed picture's own number (a picture let go of and another made in its place never
/// share one).
static NEXT_PACKED: AtomicU64 = AtomicU64::new(1);

/// How many packed pictures' tiles each thread keeps at hand (see [`LAST_READ`]).
const KEPT_READ: usize = 4;

// (const already: the lint misreads the Android target's thread locals)
#[allow(clippy::missing_const_for_thread_local)]
mod per_thread {
    use super::{Beyond, Tiles};

    thread_local! {
        /// The tiles of the packed pictures this thread read last, by their numbers (the oldest
        /// replaced): a loop reading them pixel by pixel, layer after layer, asks for them once.
        /// (Their tiles never change while unpacked, and come back alike when unpacked again: what is
        /// kept here is never wrong, only kept a little longer.)
        #[allow(clippy::type_complexity)]
        pub(super) static LAST_READ: std::cell::RefCell<(Vec<(u64, Tiles, Option<Beyond>)>, usize)> =
            const { std::cell::RefCell::new((Vec::new(), 0)) };

        /// How often this thread was refused room for pixels past the most a picture may reach
        /// (see [`super::cut_here`]).
        pub(super) static CUT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }

    #[cfg(test)]
    thread_local! {
        /// How often this thread found a packed picture's tiles again for a read (see
        /// [`super::found_again_here`]).
        pub(super) static FOUND_AGAIN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }
}

/// How often this thread has had to find a packed picture's tiles again for a read, not having
/// them at hand (a loop reading more pictures in turn than it keeps does at every read).
#[cfg(test)]
pub(crate) fn found_again_here() -> u64 {
    per_thread::FOUND_AGAIN.with(std::cell::Cell::get)
}

use per_thread::LAST_READ;

/// How often this thread has been refused room for pixels past the most a picture may reach (see
/// [`Raster::reach_over`]): what was to lie there was left out. A stroke compares it before and
/// after it lays its stamps, to say so.
pub fn cut_here() -> u64 {
    per_thread::CUT.with(std::cell::Cell::get)
}

/// Counts pixels left out past the most a picture may reach (see [`cut_here`]).
pub fn note_cut() {
    per_thread::CUT.with(|n| n.set(n.get() + 1));
}

/// `read` given packed picture `p`'s tiles and those past the canvas (unpacked if they weren't).
fn with_packed_tiles<T>(p: &Arc<Packed>, read: impl FnOnce(&[Option<Arc<Tile>>], Option<&Beyond>) -> T) -> T {
    LAST_READ.with(|last| {
        if let Ok(kept) = last.try_borrow()
            && p.is_unpacked()
            && let Some((_, tiles, beyond)) = kept.0.iter().find(|(id, _, _)| *id == p.id)
        {
            return read(tiles, beyond.as_ref());
        }
        #[cfg(test)]
        per_thread::FOUND_AGAIN.with(|n| n.set(n.get() + 1));
        let (tiles, beyond) = Packed::unpacked(p);
        let out = read(&tiles, beyond.as_ref());
        if let Ok(mut kept) = last.try_borrow_mut() {
            let (list, next) = &mut *kept;
            if list.len() < KEPT_READ {
                list.push((p.id, tiles, beyond));
            } else if let Some(slot) = list.get_mut(*next % KEPT_READ) {
                *slot = (p.id, tiles, beyond);
                *next += 1;
            }
        }
        out
    })
}

/// How many packed pictures have been unpacked so far in this process.
pub fn unpacked_count() -> u64 {
    UNPACKED.load(Ordering::Relaxed)
}

impl Packed {
    fn new(source: Source, size: (u32, u32)) -> Packed {
        let mut reaches_past = false;
        if let Source::File(s) = &source {
            crate::unpack::packed_made(s.bytes.len() as u64);
            reaches_past = reaches_past_canvas(s.at, s.area, size);
        }
        if let Source::Stored(s) = &source {
            reaches_past = reaches_past_canvas(s.at, s.area, size);
        }
        Packed {
            tiles: Mutex::new(None),
            unpacked: AtomicBool::new(false),
            held: AtomicU64::new(0),
            used: AtomicU64::new(0),
            drawn: AtomicU64::new(0),
            id: NEXT_PACKED.fetch_add(1, Ordering::Relaxed),
            source,
            size,
            reaches_past,
            window: None,
            aside: false,
        }
    }

    /// The same, what it unpacks laid within `window` (see [`Packed::window`]).
    fn within(mut self, window: Option<IRect>) -> Packed {
        self.window = window;
        self
    }

    /// A clear picture of its size, reaching as far as the picture it stands for.
    fn blank(&self) -> Raster {
        let mut r = Raster::new(self.size.0, self.size.1);
        r.wider = self.window;
        r
    }

    /// Its tiles, unpacked now if they weren't (see [`Packed::unpacked`]).
    fn tiles(this: &Arc<Packed>) -> Tiles {
        Packed::unpacked(this).0
    }

    /// Its tiles and those past the canvas, unpacked now if they weren't (a damaged picture
    /// unpacks clear, its bytes kept). When the system has no memory for its pixels it reads clear
    /// this once and stays packed, to be tried again (see [`crate::unpack::short_of_memory`]).
    fn unpacked(this: &Arc<Packed>) -> (Tiles, Option<Beyond>) {
        Packed::unpacked_whole(this).unwrap_or_else(|| (Raster::new(this.size.0, this.size.1).tiles, None))
    }

    /// As [`Packed::unpacked`], none when the system has no memory for its pixels (counted).
    fn unpacked_whole(this: &Arc<Packed>) -> Option<(Tiles, Option<Beyond>)> {
        this.mark_used();
        let mut held = this.tiles.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((t, b)) = held.as_ref() {
            return Some((Arc::clone(t), b.clone()));
        }
        let Some((tiles, beyond)) = this.unpacked_tiles() else {
            drop(held);
            crate::unpack::refused();
            return None;
        };
        *held = Some((Arc::clone(&tiles), beyond.clone()));
        let count = tiles.iter().flatten().count() + beyond.as_ref().map_or(0, |b| b.len());
        this.held.store(count as u64 * TILE_BYTES as u64, Ordering::Relaxed);
        this.unpacked.store(true, Ordering::Release);
        drop(held);
        UNPACKED.fetch_add(1, Ordering::Relaxed);
        // (read now, as it is handed over: one drawn when read took long, reading other pictures
        // meanwhile, and stamped only as it began it would go first past the budget, drawn again
        // at the next read of a tile)
        this.mark_used();
        crate::unpack::unpacked(this);
        Some((tiles, beyond))
    }

    /// Its pixels unpacked into tiles (with those past the canvas): clear when damaged, none when
    /// the system refused the memory.
    fn unpacked_tiles(&self) -> Option<(Tiles, Option<Beyond>)> {
        let read;
        let (bytes, at, area) = match &self.source {
            Source::File(s) => (s.bytes.as_slice(), s.at, s.area),
            Source::Stored(s) => {
                read = match std::fs::read(&s.path) {
                    Ok(b) => b,
                    // the file lost (the system cleared the cache): it reads clear
                    Err(_) => {
                        STORED_LOST.fetch_add(1, Ordering::Relaxed);
                        return Some((Raster::new(self.size.0, self.size.1).tiles, None));
                    }
                };
                (read.as_slice(), s.at, s.area)
            }
            Source::Drawn(draw) => {
                let mut r = draw(self.size.0, self.size.1);
                if (r.width, r.height) != self.size {
                    let mut fitted = self.blank();
                    if let Some((at, bytes)) = r.cropped() {
                        fitted.paste_any(at.x0, at.y0, at.width(), at.height(), &bytes);
                    }
                    r = fitted;
                }
                return r.own().then_some((r.tiles, r.beyond));
            }
        };
        // (within the reach of the picture it stands for: one that reached farther than its size
        // gives when it was saved or moved out of memory keeps all it held)
        let mut r = self.blank();
        let (x, y) = at;
        let t = match crate::texture::decode_checked(bytes) {
            Ok(t) => t,
            Err(crate::texture::Undecoded::NoMemory) => return None,
            // (damaged: it unpacks clear, its bytes kept)
            Err(crate::texture::Undecoded::Damaged) => return Some((r.tiles, None)),
        };
        let (w, h) = (u32::from(t.width), u32::from(t.height));
        let (aw, ah) = (area.0.min(w), area.1.min(h));
        let mut px = t.pixels;
        for p in px.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        if (aw, ah) != (w, h) {
            px = px
                .chunks_exact(w as usize * 4)
                .take(ah as usize)
                .flat_map(|row| row.get(..aw as usize * 4).unwrap_or_default().iter().copied())
                .collect();
        }
        r.paste_any(x, y, aw, ah, &px);
        Some((r.tiles, r.beyond))
    }

    /// Unpacks it now (a worker getting it ready before it is wanted).
    pub fn unpack(this: &Arc<Packed>) {
        Packed::tiles(this);
    }

    /// Whether it is unpacked.
    pub fn is_unpacked(&self) -> bool {
        self.unpacked.load(Ordering::Acquire)
    }

    /// Lets go of its pixels (they are unpacked again when next wanted); whether it held them.
    /// Never waits: one being unpacked or read this moment is left as it is.
    pub fn let_go(&self) -> bool {
        let Ok(mut held) = self.tiles.try_lock() else { return false };
        let had = held.take().is_some();
        self.unpacked.store(false, Ordering::Release);
        had
    }

    /// Read now (see [`crate::unpack::tick`]).
    pub(crate) fn mark_used(&self) {
        self.used.store(crate::unpack::tick(), Ordering::Relaxed);
    }

    /// Drawn in the frame shown now (see [`crate::unpack::now`]): kept until another is drawn.
    pub(crate) fn mark_drawn(&self) {
        self.drawn.store(crate::unpack::now(), Ordering::Relaxed);
        self.mark_used();
    }

    /// When it was last read (see [`crate::unpack::tick`]).
    pub(crate) fn used(&self) -> u64 {
        self.used.load(Ordering::Relaxed)
    }

    /// The frame it was last drawn in (see [`crate::unpack::now`]).
    pub fn drawn(&self) -> u64 {
        self.drawn.load(Ordering::Relaxed)
    }

    /// The bytes it takes unpacked: its painted tiles' while it is, else about its area's (a
    /// picture drawn when wanted: its whole size's).
    pub fn unpacked_bytes(&self) -> u64 {
        if self.is_unpacked() {
            return self.held.load(Ordering::Relaxed);
        }
        let (w, h) = match &self.source {
            Source::File(s) => s.area,
            Source::Stored(s) => s.area,
            Source::Drawn(_) => self.size,
        };
        u64::from(w) * u64::from(h) * 4
    }

    /// The bytes it takes packed (none for a picture drawn when wanted).
    pub fn packed_bytes(&self) -> u64 {
        match &self.source {
            Source::File(s) => s.bytes.len() as u64,
            // (its bytes are in the file)
            Source::Drawn(_) | Source::Stored(_) => 0,
        }
    }
}

impl Drop for Packed {
    fn drop(&mut self) {
        crate::unpack::packed_gone(self.packed_bytes());
    }
}

/// The tiles of a clear picture of `cols` × `rows` tiles: one list a size, shared by every clear
/// picture of it until one is painted (a large project holds thousands of layers with nothing
/// painted on them: a list each took gigabytes).
fn clear_tiles(cols: u32, rows: u32) -> Tiles {
    /// Sizes this small get a list of their own (as cheap as looking one up).
    const OWN_UP_TO: u32 = 16;
    let n = cols.saturating_mul(rows);
    if n <= OWN_UP_TO {
        return Arc::new(vec![None; n as usize]);
    }
    static CLEAR: OnceLock<Mutex<std::collections::HashMap<(u32, u32), Tiles>>> = OnceLock::new();
    let mut kept = CLEAR.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner);
    Arc::clone(kept.entry((cols, rows)).or_insert_with(|| Arc::new(vec![None; n as usize])))
}

/// A picture of `width` × `height` pixels in tiles.
#[derive(Clone, Debug)]
pub struct Raster {
    width: u32,
    height: u32,
    cols: u32,
    rows: u32,
    tiles: Tiles,
    /// While the picture is still packed as read: it, whose tiles stand for `tiles`.
    packed: Option<Arc<Packed>>,
    /// Stamped on every change of its tiles (see [`next_version`]; 0 while it was never painted),
    /// and kept by copies: two pictures with one stamp hold the same pixels.
    stamp: u64,
    /// Whether nothing is painted, once looked at: shared by copies until one changes (the
    /// timeline asks it of every drawing on each frame played, and a tile is looked at pixel by
    /// pixel).
    clear: Arc<OnceLock<bool>>,
    /// The tiles ever painted as one rectangle (see [`Raster::content_tile_bounds`]), once looked
    /// for: shared by copies until one changes (a frame drawn asks it of every picture several
    /// times, and every tile is looked at for it).
    tile_reach: Arc<OnceLock<IRect>>,
    /// Its tiles past the canvas (none while it is still packed: its packed picture holds them).
    beyond: Option<Beyond>,
    /// Whether pixels past the canvas's edge may lie in its own last tiles (those the edge cuts
    /// through): what a canvas-only reading leaves out there.
    past_edge: bool,
    /// How far past the canvas its pixels may lie when that is farther than its size gives (see
    /// [`Raster::reaching`]).
    wider: Option<IRect>,
}

/// Whether two sets of tiles past the canvas hold the same pixels (a tile missing in one is clear).
fn same_beyond(a: Option<&Beyond>, b: Option<&Beyond>) -> bool {
    if let (Some(a), Some(b)) = (a, b)
        && Arc::ptr_eq(a, b)
    {
        return true;
    }
    let empty = std::collections::BTreeMap::new();
    let (a, b) = (a.map_or(&empty, |m| &**m), b.map_or(&empty, |m| &**m));
    let same = |x: &Arc<Tile>, y: Option<&Arc<Tile>>| match y {
        Some(y) => Arc::ptr_eq(x, y) || x.px == y.px,
        None => x.is_clear(),
    };
    a.iter().all(|(k, t)| same(t, b.get(k))) && b.iter().all(|(k, t)| a.contains_key(k) || t.is_clear())
}

impl PartialEq for Raster {
    fn eq(&self, other: &Raster) -> bool {
        // the same packed picture is the same picture, unpacked or not
        if let (Some(a), Some(b)) = (&self.packed, &other.packed)
            && Arc::ptr_eq(a, b)
        {
            return self.width == other.width && self.height == other.height;
        }
        // one drawn only when read isn't drawn to be compared (a symbol's frame can take seconds):
        // two pictures hold the same pixels when they share a stamp (copies do)
        if self.is_undrawn() || other.is_undrawn() {
            return self.width == other.width && self.height == other.height && self.stamp == other.stamp;
        }
        self.width == other.width
            && self.height == other.height
            && self.tiles().iter().zip(other.tiles().iter()).all(|(a, b)| match (a, b) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a.px == b.px,
                (Some(t), None) | (None, Some(t)) => t.is_clear(),
            })
            && same_beyond(self.beyond_tiles().as_ref(), other.beyond_tiles().as_ref())
    }
}

impl Raster {
    /// A clear picture (at least one pixel each way).
    pub fn new(width: u32, height: u32) -> Raster {
        let (width, height) = (width.max(1), height.max(1));
        let (cols, rows) = (width.div_ceil(TILE), height.div_ceil(TILE));
        Raster {
            width,
            height,
            cols,
            rows,
            tiles: clear_tiles(cols, rows),
            packed: None,
            stamp: 0,
            clear: Arc::new(OnceLock::from(true)),
            tile_reach: Arc::new(OnceLock::new()),
            beyond: None,
            past_edge: false,
            wider: None,
        }
    }

    /// A clear picture of `width` × `height` standing in on the screen for one still packed while
    /// that is unpacked (see [`crate::unpack::ready_or_placeholder`]): told apart by
    /// [`Raster::is_placeholder`], so that what showed for its layer can stay meanwhile.
    pub(crate) fn placeholder(width: u32, height: u32) -> Raster {
        Raster { stamp: PLACEHOLDER_STAMP, ..Raster::new(width, height) }
    }

    /// Whether it is a clear picture standing in for one still being unpacked (see
    /// [`Raster::placeholder`]): it holds nothing of that picture's, so what showed for its layer
    /// before stands in for it better.
    pub fn is_placeholder(&self) -> bool {
        self.stamp == PLACEHOLDER_STAMP
    }

    /// A picture of `width` × `height` holding `source`'s pixels, left packed until they are first
    /// wanted (then unpacked once for it and all its copies). A file's picture is cropped to what
    /// is painted, so it counts as painted without being unpacked.
    pub fn packed(width: u32, height: u32, source: PackedSource) -> Raster {
        let mut r = Raster::new(width, height);
        // reaching as far as the file's picture lies (within the caps: see `Raster::reach_over`)
        let (x, y) = (i64::from(source.at.0), i64::from(source.at.1));
        let side = |v: i64| v.clamp(-(1 << 28), 1 << 28) as i32;
        let area = IRect::new(side(x), side(y), side(x + i64::from(source.area.0)), side(y + i64::from(source.area.1)));
        r.reach_over(area);
        let window = r.wider;
        r.packed = Some(Arc::new(Packed::new(Source::File(source), (r.width, r.height)).within(window)));
        r.stamp = next_version();
        r.clear = Arc::new(OnceLock::from(false));
        r
    }

    /// A picture of `width` × `height` that `draw` makes the first time its pixels are wanted
    /// (and again whenever it was let go of to keep within the memory's budget: see
    /// [`crate::unpack`]): a vector layer's art, drawn only when it is shown. It counts as painted
    /// without being drawn. `reaches_past`: what it draws may lie past the canvas (it is then
    /// placed as far as it reaches, as one painted there is); `reach`: how far it reaches when
    /// that is farther than its size gives (the reach of what `draw` makes: see
    /// [`Raster::reach_over`]).
    pub fn drawn(width: u32, height: u32, reaches_past: bool, reach: Option<IRect>, draw: Draw) -> Raster {
        let mut r = Raster::new(width, height);
        r.wider = reach.filter(|_| reaches_past);
        let mut p = Packed::new(Source::Drawn(draw), (r.width, r.height)).within(r.wider);
        p.reaches_past = reaches_past;
        r.packed = Some(Arc::new(p));
        r.stamp = next_version();
        r.clear = Arc::new(OnceLock::from(false));
        r
    }

    /// As [`Raster::drawn`], a picture costly to draw (a symbol's frame) drawn only when its pixels
    /// are read for themselves: not drawn to be compared (see [`PartialEq`]), counted or unpacked
    /// ahead, and told apart while it isn't drawn (see [`Raster::is_undrawn`]). `reaches_past`:
    /// what it draws may lie past the canvas (a symbol clip larger than its holder's canvas).
    pub fn drawn_when_read(width: u32, height: u32, reaches_past: bool, draw: Draw) -> Raster {
        let mut r = Raster::new(width, height);
        let mut p = Packed::new(Source::Drawn(draw), (r.width, r.height));
        p.aside = true;
        p.reaches_past = reaches_past;
        r.packed = Some(Arc::new(p));
        r.stamp = next_version();
        r.clear = Arc::new(OnceLock::from(false));
        r
    }

    /// The same picture, its pixels written to the file at `path` (made; removed when the last copy
    /// of the picture goes) and let go of from memory, read back from the file when next wanted:
    /// an undo step's pictures moved out of memory. Its stamp is kept. A picture with nothing
    /// painted, or still packed, comes back as it is.
    pub fn stored(&self, path: &std::path::Path) -> std::io::Result<Raster> {
        if self.packed.is_some() {
            return Ok(self.clone());
        }
        let Some((at, mut px)) = self.cropped() else { return Ok(self.clone()) };
        // in the file's colour order, as a file's picture is
        for p in px.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        let too_large = || std::io::Error::new(std::io::ErrorKind::InvalidInput, "picture too large to store");
        let width = u16::try_from(at.width()).map_err(|_| too_large())?;
        let height = u16::try_from(at.height()).map_err(|_| too_large())?;
        let container =
            crate::texture::encode(&crate::texture::Texture { width, height, pixels: px }).ok_or_else(too_large)?;
        if let Err(e) = std::fs::write(path, &container) {
            // a disk too full for it keeps no part of it
            let _ = std::fs::remove_file(path);
            return Err(e);
        }
        let bytes = container.len() as u64;
        STORED.fetch_add(bytes, Ordering::Relaxed);
        let stored = Stored { path: path.to_owned(), bytes, at: (at.x0, at.y0), area: (at.width(), at.height()) };
        let mut r = self.clone();
        r.packed = Some(Arc::new(Packed::new(Source::Stored(stored), (r.width, r.height)).within(self.wider)));
        r.tiles = clear_tiles(r.cols, r.rows);
        r.beyond = None;
        r.clear = Arc::new(OnceLock::from(false));
        Ok(r)
    }

    /// The same picture backed by `source`, its pixels as a save packed them: its tiles kept while
    /// it is unpacked (it counts as unpacked from now, drawn in the frame shown now), but let go of
    /// as a file's picture's are when the memory's budget wants (see [`crate::unpack`]) and
    /// unpacked from `source` when next wanted. Its stamp is kept. A picture packed already comes
    /// back as it is.
    pub fn backed(&self, source: PackedSource) -> Raster {
        if self.packed.is_some() {
            return self.clone();
        }
        let count = self.tiles.iter().flatten().count() + self.beyond.as_ref().map_or(0, |b| b.len());
        let mut p = Packed::new(Source::File(source), (self.width, self.height)).within(self.wider);
        p.tiles = Mutex::new(Some((Arc::clone(&self.tiles), self.beyond.clone())));
        p.held = AtomicU64::new(count as u64 * TILE_BYTES as u64);
        p.unpacked = AtomicBool::new(true);
        let p = Arc::new(p);
        p.mark_drawn();
        crate::unpack::unpacked(&p);
        let mut r = self.clone();
        r.packed = Some(p);
        r.tiles = clear_tiles(r.cols, r.rows);
        r.beyond = None;
        r.clear = Arc::new(OnceLock::from(false));
        r
    }

    /// A copy to read many pixels of among many other pictures in turn (each point of a thumbnail
    /// looked up through every layer): its tiles taken now, once. A packed picture otherwise finds
    /// them again at each read once a thread reads more pictures in turn than it keeps at hand
    /// (see [`with_packed_tiles`]). One drawn only when read is drawn now.
    pub fn for_reading(&self) -> Raster {
        let mut copy = self.clone();
        // (no memory for them: still packed, tried again as it is read)
        let _ = copy.own();
        copy
    }

    /// Whether its pixels were moved out of memory into a file of their own (see
    /// [`Raster::stored`]), and haven't been read back.
    pub fn is_stored(&self) -> bool {
        self.packed.as_ref().is_some_and(|p| matches!(p.source, Source::Stored(_)) && !p.is_unpacked())
    }

    /// Its tiles (unpacked now when it was still packed).
    fn tiles(&self) -> TilesRef<'_> {
        match &self.packed {
            Some(p) => TilesRef::Held(Packed::tiles(p)),
            None => TilesRef::Own(&self.tiles),
        }
    }

    /// About to change: unpacked first if it was still packed, and its own from then on. False when
    /// the system has no memory for its pixels: it stays packed and isn't to change (the clear
    /// picture it reads as meanwhile would take the place of what it holds, and be saved).
    #[must_use]
    fn own(&mut self) -> bool {
        let Some(p) = &self.packed else { return true };
        let Some((tiles, beyond)) = Packed::unpacked_whole(p) else { return false };
        (self.tiles, self.beyond) = (tiles, beyond);
        self.past_edge |= p.reaches_past;
        self.tile_reach = Arc::new(OnceLock::new());
        self.packed = None;
        true
    }

    /// Whether its pixels can be read now, unpacked if they weren't: false when the system has no
    /// memory for them (it reads clear meanwhile, and won't change).
    pub fn is_readable(&self) -> bool {
        self.packed.as_ref().is_none_or(|p| Packed::unpacked_whole(p).is_some())
    }

    /// Pixels may have landed past the canvas's edge in its last tiles.
    pub(crate) fn mark_past_edge(&mut self) {
        self.past_edge = true;
        self.tile_reach = Arc::new(OnceLock::new());
    }

    /// Its tiles past the canvas (unpacked now when it was still packed and reaches past it).
    pub fn beyond_tiles(&self) -> Option<Beyond> {
        match &self.packed {
            Some(p) if p.reaches_past => Packed::unpacked(p).1,
            Some(_) => None,
            None => self.beyond.clone(),
        }
    }

    /// Lets go of its tiles past the canvas (what a selection lifts never holds them).
    pub fn clear_beyond(&mut self) {
        if self.has_beyond() && self.own() {
            self.beyond = None;
            self.stamp = next_version();
            self.changing();
        }
    }

    /// Whether any of its tiles lie past the canvas (told without unpacking it).
    pub fn has_beyond(&self) -> bool {
        match &self.packed {
            Some(p) => p.reaches_past,
            None => self.past_edge || self.beyond.as_ref().is_some_and(|b| !b.is_empty()),
        }
    }

    /// How far past the canvas its pixels may lie now: the canvas grown by as much on every side as
    /// keeps the whole within [`MOST_CONTENT_PIXELS`] (a canvas that large keeps nothing past it),
    /// or as far as pixels laid farther have made it reach (see [`Raster::reach_over`]) or it was
    /// let reach (see [`Raster::reaching`]).
    pub fn reach(&self) -> IRect {
        self.wider.unwrap_or_else(|| reach_of(self.width, self.height))
    }

    /// Lets its reach take in `area` too, so that pixels may lie there: a stroke on a layer moved,
    /// turned or scaled so that the page lies past where its picture reached, a picture dropped or
    /// read back past it. Its reach grows to hold `area` as long as it stays within
    /// [`MOST_REACH_SIDE`] a side and [`MOST_REACH_PIXELS`] in all; past that it moves, holding its
    /// canvas's tiles and all it holds past them besides `area` (and as much of where it reached
    /// before as fits); and where even that doesn't fit, it goes as far toward `area` as it may,
    /// the rest of `area` left out (counted: see [`cut_here`]). Nothing it holds is ever left out
    /// of it. Whether all of `area` lies within its reach now.
    pub fn reach_over(&mut self, area: IRect) -> bool {
        let all = self.reach_toward(area);
        if !all {
            note_cut();
        }
        all
    }

    /// As [`Raster::reach_over`], nothing counted as left out where it can't take all of `area`
    /// in: room made ready for pixels that may come there (a stroke's, before it lays any).
    pub fn reach_toward(&mut self, area: IRect) -> bool {
        let reach = self.reach();
        if area.is_empty() || area.intersect(reach) == area {
            return true;
        }
        let area = whole_tiles(area);
        let wide = whole_tiles(reach).union(area);
        if within_caps(wide) {
            self.wider = Some(wide);
            return true;
        }
        // (past the caps: round what it holds, which is all within its reach)
        let held = whole_tiles(self.held_bounds()).union(whole_tiles(IRect::from_size(self.width, self.height)));
        let core = held.union(area);
        if within_caps(core) {
            self.wider = Some(grown_toward(core, wide));
            return true;
        }
        if within_caps(held) {
            let toward = grown_toward(held, core);
            // (no nearer to `area` than it was: left as it is)
            if toward.intersect(area).width() as u64 * toward.intersect(area).height() as u64
                > reach.intersect(area).width() as u64 * reach.intersect(area).height() as u64
            {
                self.wider = Some(toward);
            }
        }
        area.intersect(self.reach()) == area
    }

    /// The box round its canvas's grid and the tiles it holds (told without unpacking it: a packed
    /// picture's, where its pixels may lie; looked for once while nothing changes).
    fn held_bounds(&self) -> IRect {
        let (cols, rows) = (self.cols as i32, self.rows as i32);
        let t = TILE as i32;
        let grid = IRect::new(0, 0, cols.saturating_mul(t), rows.saturating_mul(t));
        grid.union(self.known_bounds())
    }

    /// The same picture with its pixels let lie anywhere in `area` too, besides its reach (see
    /// [`Raster::reach`]): the stamps a vector shape is traced from, which lies wherever it is
    /// drawn and not only near the canvas.
    pub fn reaching(mut self, area: IRect) -> Raster {
        self.wider = Some(self.reach().union(area));
        self
    }

    /// Where a stroke on it may paint: its canvas and a quarter of it past each edge, within its
    /// reach (see [`stroke_area`]).
    pub fn stroke_area(&self) -> IRect {
        stroke_area(self.width, self.height)
    }

    /// The tile at column `tx`, row `ty` (either may be negative or past the canvas), if any.
    pub fn tile_at(&self, tx: i32, ty: i32) -> Option<Arc<Tile>> {
        if let (Ok(x), Ok(y)) = (u32::try_from(tx), u32::try_from(ty))
            && x < self.cols
            && y < self.rows
        {
            return self.tile(x, y);
        }
        if !self.has_beyond() {
            return None;
        }
        self.beyond_tiles().and_then(|b| b.get(&(tx, ty)).cloned())
    }

    /// The version of the tile at `tx`, `ty` (see [`Raster::tile_at`]), 0 for none.
    pub fn tile_version_at(&self, tx: i32, ty: i32) -> u64 {
        self.tile_at(tx, ty).map_or(0, |t| t.version)
    }

    /// As [`Raster::tile_mut`] for any tile within [`Raster::reach`], which grows to take it in
    /// as far as it may (see [`Raster::reach_over`]); none past that.
    pub fn tile_mut_at(&mut self, tx: i32, ty: i32) -> Option<&mut Tile> {
        if let (Ok(x), Ok(y)) = (u32::try_from(tx), u32::try_from(ty))
            && x < self.cols
            && y < self.rows
        {
            return self.tile_mut(x, y);
        }
        if !self.room_for(tx, ty) {
            return None;
        }
        if !self.own() {
            return None;
        }
        self.changing();
        let map = Arc::make_mut(self.beyond.get_or_insert_with(Beyond::default));
        let tile = Arc::make_mut(map.entry((tx, ty)).or_insert_with(|| Arc::new(Tile::transparent())));
        tile.version = next_version();
        self.stamp = tile.version;
        Some(tile)
    }

    /// As [`Raster::set_tile`] for any tile within [`Raster::reach`] (either may be negative or past
    /// the canvas), which grows to take a tile in as far as it may (see [`Raster::reach_over`]);
    /// nothing past that.
    pub fn set_tile_at(&mut self, tx: i32, ty: i32, tile: Option<Arc<Tile>>) {
        if let (Ok(x), Ok(y)) = (u32::try_from(tx), u32::try_from(ty))
            && x < self.cols
            && y < self.rows
        {
            self.set_tile(x, y, tile);
            return;
        }
        if tile.is_none() && !self.beyond_tiles().is_some_and(|b| b.contains_key(&(tx, ty))) {
            return;
        }
        if (tile.is_some() && !self.room_for(tx, ty)) || !self.own() {
            return;
        }
        let map = Arc::make_mut(self.beyond.get_or_insert_with(Beyond::default));
        match tile {
            Some(t) => {
                map.insert((tx, ty), t);
            }
            None => {
                map.remove(&(tx, ty));
            }
        }
        self.stamp = next_version();
        self.changing();
    }

    /// Whether tile (`tx`, `ty`) past the canvas's grid lies within its reach, grown to take it in
    /// where it doesn't yet (see [`Raster::reach_over`]).
    fn room_for(&mut self, tx: i32, ty: i32) -> bool {
        let rect = tile_rect(tx, ty);
        if !rect.intersect(self.reach()).is_empty() {
            return true;
        }
        self.reach_over(rect);
        !rect.intersect(self.reach()).is_empty()
    }

    /// Pixels may have landed past the canvas's edge in its last tiles (told once: nothing
    /// changes when it knew).
    pub(crate) fn note_past_edge(&mut self) {
        if !self.past_edge && self.own() {
            self.mark_past_edge();
        }
    }

    /// A reader of its pixels by place, for reading many (a picture resampled): its tiles taken
    /// once, each read as [`Raster::pixel_at`] reads it.
    pub fn reader(&self) -> Reader {
        let tiles = match &self.packed {
            Some(p) => Packed::tiles(p),
            None => Arc::clone(&self.tiles),
        };
        let beyond = if self.has_beyond() { self.beyond_tiles() } else { None };
        Reader { tiles, beyond, cols: self.cols, rows: self.rows }
    }

    /// The pixel at `x`, `y` (premultiplied; past the canvas too), clear where nothing is.
    pub fn pixel_at(&self, x: i32, y: i32) -> [u8; 4] {
        if let (Ok(ux), Ok(uy)) = (u32::try_from(x), u32::try_from(y))
            && ux < self.cols * TILE
            && uy < self.rows * TILE
        {
            return self.pixel(ux, uy);
        }
        if !self.has_beyond() {
            return [0; 4];
        }
        let t = TILE as i32;
        let key = (x.div_euclid(t), y.div_euclid(t));
        let at = ((y.rem_euclid(t) * t + x.rem_euclid(t)) * 4) as usize;
        let read = |b: Option<&Beyond>| match b.and_then(|b| b.get(&key)).and_then(|t| t.px.get(at..at + 4)) {
            Some(&[r, g, b, a]) => [r, g, b, a],
            _ => [0; 4],
        };
        match &self.packed {
            Some(p) => with_packed_tiles(p, |_, beyond| read(beyond)),
            None => read(self.beyond.as_ref()),
        }
    }

    /// The tiles ever painted, past the canvas too, as one rectangle (within [`Raster::reach`]).
    pub fn content_tile_bounds(&self) -> IRect {
        *self.tile_reach.get_or_init(|| self.find_content_tile_bounds())
    }

    /// [`Raster::content_tile_bounds`], looking at every tile.
    fn find_content_tile_bounds(&self) -> IRect {
        if !self.has_beyond() {
            return self.tile_bounds();
        }
        // (the last tiles whole: pixels past the edge may lie in them)
        let mut out = IRect::EMPTY;
        let tiles = self.tiles();
        for ty in 0..self.rows {
            for tx in 0..self.cols {
                if tiles.get((ty * self.cols + tx) as usize).is_some_and(Option::is_some) {
                    out = out.union(tile_rect(tx as i32, ty as i32));
                }
            }
        }
        drop(tiles);
        out = out.intersect(self.reach());
        if let Some(b) = self.beyond_tiles() {
            for &(tx, ty) in b.keys() {
                out = out.union(tile_rect(tx, ty).intersect(self.reach()));
            }
        }
        out
    }

    /// The smallest rectangle holding every painted pixel, past the canvas too (its content
    /// area); empty when nothing is.
    pub fn content_bounds(&self) -> IRect {
        let reach = self.reach();
        let mut out = if self.has_beyond() { self.canvas_ink().intersect(reach) } else { self.painted_bounds() };
        if let Some(b) = self.beyond_tiles() {
            for (&(tx, ty), tile) in b.iter() {
                if let Some((x0, y0, x1, y1)) = ink_box(tile) {
                    let o = tile_rect(tx, ty);
                    out = out.union(IRect::new(o.x0 + x0, o.y0 + y0, o.x0 + x1, o.y0 + y1).intersect(reach));
                }
            }
        }
        out
    }

    /// The pixels inside `rect` (past the canvas too), row by row, premultiplied: `rect`'s size,
    /// clear where nothing is painted.
    pub fn read_rect_any(&self, rect: IRect) -> Vec<u8> {
        if !self.has_beyond() && rect.intersect(self.bounds()) == rect {
            return self.read_rect(rect);
        }
        let w = rect.width() as usize;
        let mut out = vec![0u8; w * rect.height() as usize * 4];
        for (tx, ty) in tiles_over(rect) {
            let Some(tile) = self.tile_at(tx, ty) else { continue };
            let o = tile_rect(tx, ty);
            let part = rect.intersect(o);
            let len = part.width() as usize * 4;
            for py in part.y0..part.y1 {
                let from = (((py - o.y0) as u32 * TILE + (part.x0 - o.x0) as u32) * 4) as usize;
                let to = (((py - rect.y0) as usize) * w + (part.x0 - rect.x0) as usize) * 4;
                if let (Some(src), Some(dst)) = (tile.px.get(from..from + len), out.get_mut(to..to + len)) {
                    dst.copy_from_slice(src);
                }
            }
        }
        out
    }

    /// As [`Raster::paste`], keeping what falls past the canvas within [`Raster::reach`].
    pub fn paste_any(&mut self, x: i32, y: i32, width: u32, height: u32, pixels: &[u8]) {
        let reach = self.reach();
        self.paste_within(reach, x, y, width, height, pixels);
    }

    /// As [`Raster::paste_any`], only what falls past the canvas (what is on it left as it is): the
    /// tiles past its grid, and what its own last tiles hold past the right and bottom edges.
    pub fn paste_past_canvas(&mut self, x: i32, y: i32, width: u32, height: u32, pixels: &[u8]) {
        let (reach, canvas) = (self.reach(), self.bounds());
        let (cols, rows) = (self.cols as i32, self.rows as i32);
        let target = IRect::new(x, y, x.saturating_add(width as i32), y.saturating_add(height as i32)).intersect(reach);
        for (tx, ty) in tiles_over(target) {
            let whole = target.intersect(tile_rect(tx, ty));
            let right = IRect::new(whole.x0.max(canvas.x1), whole.y0, whole.x1, whole.y1);
            let below = IRect::new(whole.x0, whole.y0.max(canvas.y1), whole.x1.min(canvas.x1), whole.y1);
            let own = (0..cols).contains(&tx) && (0..rows).contains(&ty);
            for part in if own { [right, below] } else { [whole, IRect::EMPTY] } {
                if part.is_empty() {
                    continue;
                }
                let bytes = (part.y0..part.y1)
                    .flat_map(|py| {
                        let from = (((py - y) as usize) * width as usize + (part.x0 - x) as usize) * 4;
                        pixels.get(from..from + part.width() as usize * 4).unwrap_or_default().iter().copied()
                    })
                    .collect::<Vec<u8>>();
                self.paste_within(part, part.x0, part.y0, part.width(), part.height(), &bytes);
            }
        }
    }

    /// Whether its pixels are there to read without unpacking it first.
    pub fn is_unpacked(&self) -> bool {
        self.packed.as_ref().is_none_or(|p| p.is_unpacked())
    }

    /// The packed picture it still is, to unpack ahead of need (none once it is its own).
    pub fn packed_part(&self) -> Option<Arc<Packed>> {
        self.packed.clone()
    }

    /// The file's picture container it still is, unchanged since it was read (from this project's
    /// file or another's, as a project taken into another): written again as it is, it needs no
    /// unpacking.
    pub fn file_container(&self) -> Option<PackedSource> {
        match &self.packed.as_ref()?.source {
            Source::File(s) => Some(s.clone()),
            Source::Drawn(_) | Source::Stored(_) => None,
        }
    }

    /// The number of the packed picture it still is (none once it is its own): a packed picture
    /// never changes, so a copy sent once under that number needs no looking at again.
    pub fn packed_id(&self) -> Option<u64> {
        self.packed.as_ref().map(|p| p.id)
    }

    /// Whether it is drawn only when read and hasn't been (see [`Raster::drawn_when_read`]): reading
    /// it now would draw it.
    pub fn is_undrawn(&self) -> bool {
        self.packed.as_ref().is_some_and(|p| p.aside && !p.is_unpacked())
    }

    /// Where its pixels may lie, told without unpacking it: a file's picture the rectangle it
    /// was cropped to, one drawn when wanted its canvas (or its reach), else the tiles painted
    /// (see [`Raster::content_tile_bounds`]).
    pub fn known_bounds(&self) -> IRect {
        match self.packed.as_ref().filter(|p| !p.is_unpacked()) {
            Some(p) => match &p.source {
                Source::File(PackedSource { at, area, .. }) | Source::Stored(Stored { at, area, .. }) => {
                    let (x, y) = (i64::from(at.0), i64::from(at.1));
                    let clamp = |v: i64| v.clamp(-(1 << 24), 1 << 24) as i32;
                    let r = IRect::new(clamp(x), clamp(y), clamp(x + i64::from(area.0)), clamp(y + i64::from(area.1)));
                    r.intersect(if p.reaches_past { self.reach() } else { self.bounds() })
                }
                Source::Drawn(_) if p.reaches_past => self.reach(),
                Source::Drawn(_) => self.bounds(),
            },
            None => self.content_tile_bounds(),
        }
    }

    /// The rectangle its file keeps the picture cropped to, while it is still the file's (none once
    /// painted on): what another program cropped may lie a few pixels round the ink.
    pub fn file_box(&self) -> Option<IRect> {
        match &self.packed.as_ref()?.source {
            Source::File(PackedSource { at, area, .. }) | Source::Stored(Stored { at, area, .. }) => {
                let end = |at: i32, side: u32| at.saturating_add(i32::try_from(side).unwrap_or(i32::MAX));
                Some(IRect::new(at.0, at.1, end(at.0, area.0), end(at.1, area.1)))
            }
            Source::Drawn(_) => None,
        }
    }

    /// It is drawn in the frame shown now: kept unpacked until another frame is drawn (see
    /// [`crate::unpack::next_frame`]).
    pub fn mark_drawn(&self) {
        if let Some(p) = &self.packed {
            p.mark_drawn();
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Tiles across and down.
    pub fn grid(&self) -> (u32, u32) {
        (self.cols, self.rows)
    }

    fn slot(&self, tx: u32, ty: u32) -> Option<usize> {
        (tx < self.cols && ty < self.rows).then_some((ty * self.cols + tx) as usize)
    }

    /// The tile at column `tx`, row `ty`, if it was ever painted.
    pub fn tile(&self, tx: u32, ty: u32) -> Option<Arc<Tile>> {
        let i = self.slot(tx, ty)?;
        match &self.packed {
            None => self.tiles.get(i).and_then(Clone::clone),
            Some(_) => self.tiles().get(i).and_then(Clone::clone),
        }
    }

    /// Each tile (none where nothing was ever painted), row by row: for reading all of them, the
    /// picture unpacked (if it was packed) once for the lot.
    pub fn all_tiles(&self) -> Vec<Option<Arc<Tile>>> {
        self.tiles().to_vec()
    }

    /// Changes with every change of its pixels and is kept by copies (0 for a picture never
    /// painted): what tells whether a picture changed without looking at each of its tiles.
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    /// The tile's version, 0 for none.
    pub fn tile_version(&self, tx: u32, ty: u32) -> u64 {
        self.tile(tx, ty).map_or(0, |t| t.version)
    }

    /// The tile at `tx`, `ty` to change: made clear if there was none, copied if shared, and
    /// stamped with a new version. None outside the picture.
    pub fn tile_mut(&mut self, tx: u32, ty: u32) -> Option<&mut Tile> {
        let i = self.slot(tx, ty)?;
        if !self.own() {
            return None;
        }
        self.changing();
        let slot = Arc::make_mut(&mut self.tiles).get_mut(i)?;
        let tile = Arc::make_mut(slot.get_or_insert_with(|| Arc::new(Tile::transparent())));
        tile.version = next_version();
        self.stamp = tile.version;
        Some(tile)
    }

    /// Puts `tile` (or none) at `tx`, `ty`, as another picture of the same size had it.
    pub fn set_tile(&mut self, tx: u32, ty: u32, tile: Option<Arc<Tile>>) {
        if !self.own() {
            return;
        }
        if let Some(i) = self.slot(tx, ty)
            && let Some(slot) = Arc::make_mut(&mut self.tiles).get_mut(i)
        {
            *slot = tile;
            self.stamp = next_version();
            self.changing();
        }
    }

    /// Its pixels are changing: whether it is clear and which tiles are painted are to be looked
    /// at again (by it alone, if copies shared the answers so far).
    fn changing(&mut self) {
        if self.clear.get().is_some() || Arc::strong_count(&self.clear) > 1 {
            self.clear = Arc::new(OnceLock::new());
        }
        if self.tile_reach.get().is_some() || Arc::strong_count(&self.tile_reach) > 1 {
            self.tile_reach = Arc::new(OnceLock::new());
        }
    }

    /// Whether `other` shares every tile with it as it is (a copy neither has changed since).
    pub fn shares_all(&self, other: &Raster) -> bool {
        match (&self.packed, &other.packed) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => {
                Arc::ptr_eq(&self.tiles, &other.tiles)
                    && match (&self.beyond, &other.beyond) {
                        (None, None) => true,
                        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                        _ => false,
                    }
            }
            _ => false,
        }
    }

    /// The bytes of the tiles it holds that `later` (a later state of the same picture) doesn't:
    /// what keeping it beside `later` costs. Tiles are told apart by where they live, not by what
    /// they hold: a tile copied to be changed counts, one shared doesn't.
    pub fn bytes_beyond(&self, later: &Raster) -> u64 {
        if self.shares_all(later) {
            return 0;
        }
        // still packed (or never drawn): no tiles of its own to keep; and a later picture still
        // packed shares none of its tiles (neither is unpacked to be counted)
        if !self.is_unpacked() {
            return 0;
        }
        if !later.is_unpacked() {
            return self.painted_bytes();
        }
        let mut held = 0;
        if (self.cols, self.rows) == (later.cols, later.rows) {
            for (mine, theirs) in self.tiles().iter().zip(later.tiles().iter()) {
                if let Some(t) = mine
                    && !theirs.as_ref().is_some_and(|u| Arc::ptr_eq(t, u))
                {
                    held += TILE_BYTES as u64;
                }
            }
        } else {
            // a picture cropped or grown: its tiles may sit elsewhere in the later one
            let kept: std::collections::HashSet<*const Tile> =
                later.tiles().iter().flatten().map(Arc::as_ptr).collect();
            held = self.tiles().iter().flatten().filter(|t| !kept.contains(&Arc::as_ptr(t))).count() as u64
                * TILE_BYTES as u64;
        }
        if let Some(mine) = self.beyond_tiles() {
            let theirs = later.beyond_tiles();
            let shared = |k: &(i32, i32), t: &Arc<Tile>| {
                theirs.as_ref().and_then(|b| b.get(k)).is_some_and(|u| Arc::ptr_eq(t, u))
            };
            held += mine.iter().filter(|(k, t)| !shared(k, t)).count() as u64 * TILE_BYTES as u64;
        }
        held
    }

    /// The bytes its painted tiles take (none while it is still packed).
    /// Each of its painted tiles' address (the same for a tile it shares with another picture),
    /// none while it is packed: memory counted once however many pictures share a tile.
    pub fn tile_addresses(&self) -> Vec<usize> {
        if !self.is_unpacked() {
            return Vec::new();
        }
        let mut out: Vec<usize> = self.tiles().iter().flatten().map(|t| Arc::as_ptr(t) as usize).collect();
        out.extend(self.beyond_tiles().iter().flat_map(|b| b.values()).map(|t| Arc::as_ptr(t) as usize));
        out
    }

    pub fn painted_bytes(&self) -> u64 {
        if !self.is_unpacked() {
            return 0;
        }
        let beyond = self.beyond_tiles().map_or(0, |b| b.len());
        (self.tiles().iter().flatten().count() + beyond) as u64 * TILE_BYTES as u64
    }

    /// The pixel at `x`, `y` (premultiplied), clear outside the picture. As quick for a packed
    /// picture as for one of its own once unpacked: a loop reading pixel after pixel (an export
    /// scaling a picture down, a thumbnail) takes its tiles once (see [`with_packed_tiles`]).
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let Some(i) = self.slot(x / TILE, y / TILE) else { return [0; 4] };
        let at = (((y % TILE) * TILE + x % TILE) * 4) as usize;
        let read = |tiles: &[Option<Arc<Tile>>]| match tiles
            .get(i)
            .and_then(Option::as_ref)
            .and_then(|t| t.px.get(at..at + 4))
        {
            Some(&[r, g, b, a]) => [r, g, b, a],
            _ => [0; 4],
        };
        match &self.packed {
            None => read(&self.tiles),
            Some(p) => with_packed_tiles(p, |tiles, _| read(tiles)),
        }
    }

    /// Whether nothing is painted (past the canvas either).
    pub fn is_clear(&self) -> bool {
        *self.clear.get_or_init(|| {
            self.tiles().iter().flatten().all(|t| t.is_clear())
                && self.beyond_tiles().is_none_or(|b| b.values().all(|t| t.is_clear()))
        })
    }

    /// Clears everything.
    pub fn clear(&mut self) {
        *self = Raster::new(self.width, self.height);
    }

    /// Lets go of tiles that are fully transparent.
    pub fn drop_clear_tiles(&mut self) {
        if self.tiles().iter().flatten().any(|t| t.is_clear()) && self.own() {
            self.tile_reach = Arc::new(OnceLock::new());
            for slot in Arc::make_mut(&mut self.tiles).iter_mut() {
                if slot.as_ref().is_some_and(|t| t.is_clear()) {
                    *slot = None;
                }
            }
        }
        if self.beyond_tiles().is_some_and(|b| b.values().any(|t| t.is_clear())) && self.own() {
            self.tile_reach = Arc::new(OnceLock::new());
            if let Some(b) = self.beyond.as_mut() {
                Arc::make_mut(b).retain(|_, t| !t.is_clear());
            }
        }
        if self.beyond.as_ref().is_some_and(|b| b.is_empty()) {
            self.beyond = None;
        }
    }

    /// The whole picture.
    pub fn bounds(&self) -> IRect {
        IRect::from_size(self.width, self.height)
    }

    /// The tiles `rect` touches, as (column, row), clipped to the picture.
    pub fn tiles_in(&self, rect: IRect) -> impl Iterator<Item = (u32, u32)> + use<> {
        let r = rect.intersect(self.bounds());
        let (t0x, t0y) = ((r.x0.max(0) as u32) / TILE, (r.y0.max(0) as u32) / TILE);
        let (t1x, t1y) =
            if r.is_empty() { (t0x, t0y) } else { ((r.x1 as u32).div_ceil(TILE), (r.y1 as u32).div_ceil(TILE)) };
        (t0y..t1y).flat_map(move |ty| (t0x..t1x).map(move |tx| (tx, ty)))
    }

    /// The pixels inside `rect` (clipped to the picture), row by row, premultiplied.
    pub fn read_rect(&self, rect: IRect) -> Vec<u8> {
        let r = rect.intersect(self.bounds());
        let w = r.width() as usize;
        let mut out = vec![0u8; w * r.height() as usize * 4];
        // each tile's part copied a row at a time; where there is no tile it stays clear
        for (tx, ty) in self.tiles_in(r) {
            let Some(tile) = self.tile(tx, ty) else { continue };
            let (ox, oy) = ((tx * TILE) as i32, (ty * TILE) as i32);
            let part = r.intersect(IRect::new(ox, oy, ox + TILE as i32, oy + TILE as i32));
            let len = part.width() as usize * 4;
            for py in part.y0..part.y1 {
                let from = (((py - oy) as u32 * TILE + (part.x0 - ox) as u32) * 4) as usize;
                let to = (((py - r.y0) as usize) * w + (part.x0 - r.x0) as usize) * 4;
                if let (Some(src), Some(dst)) = (tile.px.get(from..from + len), out.get_mut(to..to + len)) {
                    dst.copy_from_slice(src);
                }
            }
        }
        out
    }

    /// Paints `upper` (a picture of the same size) over this one at `opacity`: what merging a
    /// layer down does.
    pub fn composite_over(&mut self, upper: &Raster, opacity: f32) {
        let o = if opacity.is_finite() { opacity.clamp(0.0, 1.0) } else { return };
        let (cols, rows) = self.grid();
        if upper.grid() != (cols, rows) || o <= 0.0 {
            return;
        }
        self.past_edge |= upper.past_edge;
        let lay = |tile: &mut Tile, top: &Tile| lay_pixels_over(&mut tile.px, &top.px, o);
        for ty in 0..rows {
            for tx in 0..cols {
                let Some(top) = upper.tile(tx, ty) else { continue };
                // over nothing at full strength each pixel comes out as the upper's: its tile is
                // shared rather than copied
                if o >= 1.0 && self.tile(tx, ty).is_none() {
                    self.set_tile(tx, ty, Some(top));
                    continue;
                }
                let Some(tile) = self.tile_mut(tx, ty) else { continue };
                lay(tile, &top);
            }
        }
        // (and what lies past the canvas)
        for (&(tx, ty), top) in upper.beyond_tiles().iter().flat_map(|b| b.iter()) {
            if let Some(tile) = self.tile_mut_at(tx, ty) {
                lay(tile, top);
            }
        }
    }

    /// The painted part, past the canvas too (its content area): its rectangle and its pixels
    /// (premultiplied, row by row); none when nothing is painted.
    pub fn cropped(&self) -> Option<(IRect, Vec<u8>)> {
        let r = self.content_bounds();
        (!r.is_empty()).then(|| (r, self.read_rect_any(r)))
    }

    /// Writes `pixels` (premultiplied, `width` x `height`, row by row) with their top-left corner
    /// at `x`, `y`, over what is there; the part off the picture is left out.
    pub fn paste(&mut self, x: i32, y: i32, width: u32, height: u32, pixels: &[u8]) {
        let b = self.bounds();
        self.paste_within(b, x, y, width, height, pixels);
    }

    /// As [`Raster::paste`], the part off `clip` left out.
    fn paste_within(&mut self, clip: IRect, x: i32, y: i32, width: u32, height: u32, pixels: &[u8]) {
        if pixels.len() < (width as usize) * (height as usize) * 4 {
            return;
        }
        let target = IRect::new(x, y, x.saturating_add(width as i32), y.saturating_add(height as i32)).intersect(clip);
        for (tx, ty) in tiles_over(target) {
            let o = tile_rect(tx, ty);
            let (ox, oy) = (o.x0, o.y0);
            let part = target.intersect(o);
            // a part of only clear pixels makes no tile
            let has_ink = (part.y0..part.y1).any(|py| {
                let from = (((py - y) as usize) * width as usize + (part.x0 - x) as usize) * 4;
                let to = from + part.width() as usize * 4;
                pixels.get(from..to).is_some_and(|row| row.iter().skip(3).step_by(4).any(|a| *a > 0))
            });
            if !has_ink && self.tile_at(tx, ty).is_none() {
                continue;
            }
            // (a canvas tile the edge cuts through holding pixels past it)
            let own = (0..self.cols as i32).contains(&tx) && (0..self.rows as i32).contains(&ty);
            if has_ink && own && part.intersect(self.bounds()) != part {
                self.past_edge = true;
            }
            let Some(tile) = self.tile_mut_at(tx, ty) else { continue };
            for py in part.y0..part.y1 {
                let from = (((py - y) as usize) * width as usize + (part.x0 - x) as usize) * 4;
                let to = from + part.width() as usize * 4;
                let at = (((py - oy) as u32 * TILE + (part.x0 - ox) as u32) * 4) as usize;
                if let (Some(src), Some(dst)) = (pixels.get(from..to), tile.px.get_mut(at..at + (to - from))) {
                    dst.copy_from_slice(src);
                }
            }
        }
    }

    /// The tiles ever painted, as one rectangle (cut to the picture): quick, and holding every
    /// painted pixel.
    pub fn tile_bounds(&self) -> IRect {
        let mut out = IRect::EMPTY;
        for ty in 0..self.rows {
            for tx in 0..self.cols {
                if self.tile(tx, ty).is_some() {
                    let (x, y) = ((tx * TILE) as i32, (ty * TILE) as i32);
                    out = out.union(IRect::new(x, y, x + TILE as i32, y + TILE as i32));
                }
            }
        }
        out.intersect(self.bounds())
    }

    /// The smallest rectangle holding every painted pixel, empty when nothing is.
    pub fn painted_bounds(&self) -> IRect {
        self.canvas_ink().intersect(self.bounds())
    }

    /// The box round the painted pixels of its own tiles, past the edge in its last tiles too.
    fn canvas_ink(&self) -> IRect {
        let mut out = IRect::EMPTY;
        // (its tiles taken once: a packed picture let go of on the way, past the memory's budget,
        // isn't unpacked again for the next tile)
        let tiles = self.tiles();
        for ty in 0..self.rows {
            for tx in 0..self.cols {
                let Some(tile) = self.slot(tx, ty).and_then(|i| tiles.get(i)).and_then(Option::as_ref) else {
                    continue;
                };
                if let Some((x0, y0, x1, y1)) = ink_box(tile) {
                    let (ox, oy) = ((tx * TILE) as i32, (ty * TILE) as i32);
                    out = out.union(IRect::new(ox + x0, oy + y0, ox + x1, oy + y1));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_moved_to_a_file_reads_back_the_same_and_its_file_goes_with_its_last_copy() {
        let dir = std::env::temp_dir().join(format!("tooncraft-stored-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("1.dvtx");
        // 300 × 200 with a band of colours, some of it past the canvas
        let mut r = Raster::new(300, 200);
        let band: Vec<u8> = (0..120 * 40).flat_map(|i| [(i % 251) as u8, (i % 7 * 30) as u8, 90, 255]).collect();
        r.paste_any(220, 30, 120, 40, &band);
        r.paste(10, 150, 120, 40, &band);
        assert!(r.has_beyond());
        let reach = r.reach();
        let before = r.read_rect_any(reach);
        let held = r.painted_bytes();
        let files = stored_bytes();
        let s = r.stored(&path).unwrap();
        // packed: nothing held in memory, the file far smaller than the tiles, the stamp kept
        assert!(s.is_stored() && path.exists());
        assert_eq!(s.painted_bytes(), 0);
        let written = std::fs::metadata(&path).unwrap().len();
        assert!(written * 2 < held, "{written} against {held}");
        assert!(stored_bytes() >= files + written);
        assert_eq!(s.stamp(), r.stamp());
        // read back: every pixel the same, on and past the canvas
        let copy = s.clone();
        assert_eq!(copy.read_rect_any(reach), before);
        assert!(!copy.is_stored());
        // the file stays while a copy holds it; goes with the last
        drop(s);
        assert!(path.exists());
        drop(copy);
        assert!(!path.exists());
        // nothing painted, or still packed: as it was, no file
        let blank = Raster::new(50, 50);
        assert!(!blank.stored(&dir.join("2.dvtx")).unwrap().is_stored());
        assert!(!dir.join("2.dvtx").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The quick rounding gives what rounding half away from nothing and keeping within 0 to 255
    /// does: every value from a quarter to 300, those round the halves and the ends, odd ones.
    #[test]
    fn the_quick_rounding_gives_what_rounding_and_clamping_give() {
        let slow = |v: f32| v.round().clamp(0.0, 255.0) as u8;
        let mut v = 0.25f32;
        while v < 300.0 {
            assert_eq!(round_u8(v), slow(v), "{v}");
            v = f32::from_bits(v.to_bits() + 1);
        }
        let odd =
            [0.0, -0.0, 1e-30, 0.1, 0.249_999_98, 0.499_999_97, 0.5, -0.4, -0.5, -0.6, -1.0, -300.0, 254.5, 255.499_98];
        let more =
            [255.5, 256.0, 1e7, 3e9, 5e9, f32::MAX, f32::INFINITY, f32::NEG_INFINITY, f32::NAN, f32::MIN_POSITIVE];
        for v in odd.into_iter().chain(more) {
            assert_eq!(round_u8(v), slow(v), "{v}");
        }
    }

    /// Laying a picture over another quickly gives the sums laying them pixel by pixel gives (each
    /// channel the upper's at the opacity and the lower's at what is left, rounded): opaque, clear,
    /// half clear and clear-but-coloured pixels, at full strength and less; a tile laid over none
    /// at full strength is the upper's own.
    #[test]
    fn laying_over_quickly_gives_the_same_sums() {
        let slow = |d: [u8; 4], s: [u8; 4], o: f32| -> [u8; 4] {
            let sa = f32::from(s[3]) / 255.0 * o;
            let mut out = d;
            for (d, s) in out.iter_mut().zip(s) {
                *d = (f32::from(s) * o + f32::from(*d) * (1.0 - sa)).round().clamp(0.0, 255.0) as u8;
            }
            out
        };
        let mut seed = 7u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 24) as u8
        };
        let pixel = |next: &mut dyn FnMut() -> u8| -> [u8; 4] {
            match next() % 5 {
                0 => [0; 4],
                1 => {
                    let a = 255;
                    [next() % 128 + 64, next(), 0, a]
                }
                2 => [next() % 3, 1, 0, 0],
                _ => {
                    let a = next();
                    [next().min(a), next().min(a), next().min(a), a]
                }
            }
        };
        for o in [1.0, 0.999, 0.5, 0.1] {
            let (mut under, mut top) = (vec![0u8; TILE_BYTES], vec![0u8; TILE_BYTES]);
            for (d, s) in under.as_chunks_mut::<4>().0.iter_mut().zip(top.as_chunks_mut::<4>().0) {
                *d = pixel(&mut next);
                *s = pixel(&mut next);
            }
            let want: Vec<u8> = under
                .as_chunks::<4>()
                .0
                .iter()
                .zip(top.as_chunks::<4>().0)
                .flat_map(|(d, s)| slow(*d, *s, o))
                .collect();
            let mut got = under.clone();
            lay_pixels_over(&mut got, &top, o);
            assert_eq!(got, want, "opacity {o}");
            // the same through whole pictures, one with a tile where the lower has none
            let mut lower = Raster::new(100, 70);
            lower.paste(0, 0, 64, 64, &under);
            let mut upper = Raster::new(100, 70);
            upper.paste(0, 0, 64, 64, &top);
            upper.paste(64, 0, 36, 64, &top[..36 * 64 * 4]);
            lower.composite_over(&upper, o);
            assert_eq!(lower.read_rect(IRect::new(0, 0, 64, 64)), want, "opacity {o}");
            let alone: Vec<u8> =
                top[..36 * 64 * 4].as_chunks::<4>().0.iter().flat_map(|s| slow([0; 4], *s, o)).collect();
            assert_eq!(lower.read_rect(IRect::new(64, 0, 100, 64)), alone, "opacity {o}: over nothing");
            if o >= 1.0 {
                assert!(Arc::ptr_eq(&lower.tile(1, 0).unwrap(), &upper.tile(1, 0).unwrap()), "shared, not copied");
            }
        }
    }

    #[test]
    fn a_rect_read_and_the_painted_bounds_are_as_pixel_by_pixel() {
        // a picture of part tiles, painted in places, one pixel past its edge in a tile of its own
        let mut r = Raster::new(150, 100);
        r.paste(3, 5, 2, 1, &[9, 8, 7, 6].repeat(2));
        r.paste(140, 70, 10, 30, &(0..300u32).flat_map(|k| [k as u8, 0, 0, (k % 3) as u8]).collect::<Vec<_>>());
        r.paste(64, 0, 64, 64, &[0; 64 * 64 * 4]);
        if let Some(t) = r.tile_mut(2, 0) {
            t.px[(10 * TILE as usize + 30) * 4 + 3] = 200;
        }
        let pixels = |rect: IRect| -> Vec<u8> {
            let r = &r;
            let rect = rect.intersect(r.bounds());
            (rect.y0..rect.y1).flat_map(|y| (rect.x0..rect.x1).flat_map(move |x| r.pixel(x as u32, y as u32))).collect()
        };
        for rect in [
            r.bounds(),
            IRect::new(-5, -5, 70, 66),
            IRect::new(63, 1, 65, 99),
            IRect::new(130, 60, 400, 400),
            IRect::EMPTY,
        ] {
            assert_eq!(r.read_rect(rect), pixels(rect), "{rect:?}");
        }
        // every pixel with any alpha, the one past the edge too (then cut to the picture)
        let mut want = IRect::EMPTY;
        for ty in 0..r.rows {
            for tx in 0..r.cols {
                let tile = r.tile(tx, ty);
                for (i, p) in tile.as_ref().map_or(&[][..], |t| t.px.as_chunks::<4>().0).iter().enumerate() {
                    if p[3] > 0 {
                        let (x, y) = ((tx * TILE + i as u32 % TILE) as i32, (ty * TILE + i as u32 / TILE) as i32);
                        want = want.union(IRect::new(x, y, x + 1, y + 1));
                    }
                }
            }
        }
        assert_eq!(r.painted_bounds(), want.intersect(r.bounds()));
        assert_eq!(r.painted_bounds(), IRect::new(3, 5, 150, 100));
    }

    #[test]
    fn tiles_are_shared_until_changed_and_stamped_on_change() {
        let mut a = Raster::new(100, 70);
        assert_eq!(a.grid(), (2, 2));
        assert!(a.is_clear());
        a.tile_mut(1, 1).unwrap().px[0..4].copy_from_slice(&[10, 20, 30, 255]);
        assert_eq!(a.pixel(64, 64), [10, 20, 30, 255]);
        let v = a.tile_version(1, 1);
        let mut b = a.clone();
        assert!(Arc::ptr_eq(&a.tile(1, 1).unwrap(), &b.tile(1, 1).unwrap()));
        b.tile_mut(1, 1).unwrap().px[0] = 99;
        // the copy changed alone, with a new stamp
        assert_eq!(a.pixel(64, 64)[0], 10);
        assert_eq!(b.pixel(64, 64)[0], 99);
        assert!(b.tile_version(1, 1) > v);
        assert_eq!(a.tile_version(0, 0), 0);
        assert!(a.tile_mut(2, 0).is_none());
    }

    #[test]
    fn the_painted_tiles_rectangle_is_looked_for_once_and_again_after_a_change() {
        let mut a = Raster::new(256, 256);
        assert!(a.content_tile_bounds().is_empty());
        a.paste(70, 70, 1, 1, &[9, 9, 9, 255]);
        let first = a.content_tile_bounds();
        assert_eq!(first, IRect::new(64, 64, 128, 128));
        // a copy shares the answer until either changes
        let mut b = a.clone();
        assert!(Arc::ptr_eq(&a.tile_reach, &b.tile_reach) && b.tile_reach.get() == Some(&first));
        b.paste(200, 10, 1, 1, &[9, 9, 9, 255]);
        assert_eq!(b.content_tile_bounds(), IRect::new(64, 0, 256, 128));
        assert_eq!(a.content_tile_bounds(), first);
        b.set_tile(3, 0, None);
        assert_eq!(b.content_tile_bounds(), first);
        // pixels past the canvas widen it
        b.paste_past_canvas(-10, 70, 1, 1, &[9, 9, 9, 255]);
        let wide = b.content_tile_bounds();
        assert!(wide.x0 < 0 && wide.x1 == 128, "{wide:?}");
    }

    #[test]
    fn a_pictures_stamp_moves_with_each_change_and_stays_with_its_copies() {
        let mut a = Raster::new(200, 100);
        assert_eq!(a.stamp(), 0);
        // painting stamps it anew, and a copy keeps the stamp until it changes on its own
        a.paste(10, 10, 4, 4, &[1, 2, 3, 255].repeat(16));
        let painted = a.stamp();
        assert_ne!(painted, 0);
        let mut b = a.clone();
        assert_eq!(b.stamp(), painted);
        b.tile_mut(1, 1).unwrap().px[0] = 7;
        assert!(b.stamp() != painted && a.stamp() == painted);
        // a tile put in, a merge, a clear: each a change; letting go of clear tiles isn't one
        let before = b.stamp();
        b.set_tile(0, 0, a.tile(0, 0));
        assert_ne!(b.stamp(), before);
        let before = b.stamp();
        b.composite_over(&a, 0.5);
        assert_ne!(b.stamp(), before);
        b.tile_mut(2, 1).unwrap();
        let before = b.stamp();
        b.drop_clear_tiles();
        assert_eq!(b.stamp(), before);
        b.clear();
        assert_eq!(b.stamp(), 0);
        // whether it is clear, told once and kept until it changes, by each copy for itself
        let mut d = Raster::new(200, 100);
        assert!(d.is_clear());
        d.tile_mut(0, 0).unwrap();
        assert!(d.is_clear(), "a clear tile made is still clear");
        let e = d.clone();
        d.tile_mut(0, 0).unwrap().px[3] = 255;
        assert!(!d.is_clear() && e.is_clear());
        let f = d.clone();
        d.tile_mut(0, 0).unwrap().px[3] = 0;
        assert!(d.is_clear() && !f.is_clear());
        d.set_tile(0, 0, f.tile(0, 0));
        assert!(!d.is_clear());
        // an earlier copy put back (an undo) brings its stamp back
        let mut c = a.clone();
        c.paste(0, 0, 1, 1, &[9, 9, 9, 255]);
        c = a.clone();
        assert_eq!(c.stamp(), painted);
    }

    #[test]
    fn tiles_in_a_rect_and_reading_it_back() {
        let r = Raster::new(200, 100);
        let tiles: Vec<_> = r.tiles_in(IRect::new(60, 10, 130, 70)).collect();
        assert_eq!(tiles, vec![(0, 0), (1, 0), (2, 0), (0, 1), (1, 1), (2, 1)]);
        assert_eq!(r.tiles_in(IRect::new(-50, -50, -1, -1)).count(), 0);
        assert_eq!(r.tiles_in(IRect::new(190, 90, 400, 400)).collect::<Vec<_>>(), vec![(2, 1), (3, 1)]);
        assert_eq!(r.read_rect(IRect::new(195, 95, 300, 300)).len(), 5 * 5 * 4);
    }

    #[test]
    fn the_painted_part_crops_out_and_pastes_back() {
        let mut r = Raster::new(200, 150);
        assert!(r.cropped().is_none());
        r.tile_mut(1, 1).unwrap().px[(5 * TILE as usize + 3) * 4..][..4].copy_from_slice(&[1, 2, 3, 255]);
        r.tile_mut(2, 2).unwrap().px[..4].copy_from_slice(&[9, 9, 9, 128]);
        let (rect, px) = r.cropped().unwrap();
        assert_eq!(rect, IRect::new(67, 69, 129, 129));
        let mut back = Raster::new(200, 150);
        back.paste(rect.x0, rect.y0, rect.width(), rect.height(), &px);
        assert_eq!(back, r);
        // only tiles with paint are made, and what falls off the picture is left out
        assert!(back.tile(1, 2).is_none());
        let mut edge = Raster::new(50, 50);
        edge.paste(40, 40, 20, 20, &vec![255; 20 * 20 * 4]);
        assert_eq!(edge.pixel(49, 49), [255; 4]);
        assert_eq!(edge.painted_bounds(), IRect::new(40, 40, 50, 50));
        edge.paste(0, 0, 10, 10, &[0; 3]);
    }

    #[test]
    fn a_picture_composites_over_another() {
        let mut lower = Raster::new(70, 10);
        lower.tile_mut(0, 0).unwrap().px[0..4].copy_from_slice(&[0, 0, 255, 255]);
        let mut upper = Raster::new(70, 10);
        upper.tile_mut(0, 0).unwrap().px[0..4].copy_from_slice(&[255, 0, 0, 255]);
        upper.tile_mut(1, 0).unwrap().px[0..4].copy_from_slice(&[0, 128, 0, 128]);
        lower.composite_over(&upper, 0.5);
        assert_eq!(lower.pixel(0, 0), [128, 0, 128, 255]);
        assert_eq!(lower.pixel(64, 0), [0, 64, 0, 64]);
        lower.composite_over(&Raster::new(5, 5), 1.0);
        assert_eq!(lower.pixel(0, 0), [128, 0, 128, 255]);
    }

    #[test]
    fn clear_tiles_are_dropped_and_painted_bounds_found() {
        let mut r = Raster::new(130, 130);
        r.tile_mut(0, 0);
        r.tile_mut(1, 1).unwrap().px[((3 * TILE + 5) * 4 + 3) as usize] = 255;
        assert_eq!(r.painted_bounds(), IRect::new(69, 67, 70, 68));
        r.drop_clear_tiles();
        assert!(r.tile(0, 0).is_none() && r.tile(1, 1).is_some());
        assert!(Raster::new(10, 10).painted_bounds().is_empty());
    }

    #[test]
    fn a_packed_picture_unpacks_once_for_all_its_copies_and_holds_the_files_pixels() {
        // a picture as a file packs it (blue, green, red), its top left 30 x 20 landing at (5, 7)
        let (w, h) = (40u16, 30u16);
        let rgba: Vec<u8> =
            (0..usize::from(w) * usize::from(h)).flat_map(|i| [(i % 251) as u8, 10, 200, 255]).collect();
        let bgr: Vec<u8> = rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
        let bytes = crate::texture::encode(&crate::texture::Texture { width: w, height: h, pixels: bgr }).unwrap();
        let source = PackedSource { bytes: Arc::new(bytes.clone()), at: (5, 7), area: (30, 20) };
        let packed = Raster::packed(100, 80, source);
        let copy = packed.clone();
        // counted as painted, the same as its copies, nothing taken: all without unpacking
        assert!(!packed.is_unpacked() && !packed.is_clear());
        assert!(packed == copy && packed.shares_all(&copy));
        assert_eq!(packed.painted_bytes(), 0);
        assert!(!packed.is_unpacked());
        assert!(packed.stamp() != 0);
        // read: unpacked once, for the copy too, the area where it belongs
        let mut eager = Raster::new(100, 80);
        let area: Vec<u8> =
            rgba.chunks_exact(usize::from(w) * 4).take(20).flat_map(|r| r[..30 * 4].iter().copied()).collect();
        eager.paste(5, 7, 30, 20, &area);
        assert_eq!(packed.read_rect(packed.bounds()), eager.read_rect(eager.bounds()));
        assert!(packed.is_unpacked() && copy.is_unpacked());
        assert_eq!(packed.painted_bounds(), IRect::new(5, 7, 35, 27));
        // changed, a copy is its own picture; the packed one stays as it was
        let mut changed = copy.clone();
        changed.paste(0, 0, 1, 1, &[1, 2, 3, 255]);
        assert!(changed.packed_part().is_none() && packed.packed_part().is_some());
        assert_ne!(changed, packed);
        assert_ne!(changed.stamp(), packed.stamp());
        assert_eq!(packed.pixel(0, 0), [0; 4]);
        assert_eq!(changed.pixel(6, 8), packed.pixel(6, 8));
        // damaged: it unpacks clear (its bytes stay with it, to be written back as they came)
        let bad =
            Raster::packed(10, 10, PackedSource { bytes: Arc::new(bytes[..12].to_vec()), at: (0, 0), area: (5, 5) });
        assert_eq!(bad.pixel(1, 1), [0; 4]);
        assert!(bad.is_unpacked() && bad.packed_part().is_some());
    }

    /// A picture of its own backed by its packed bytes keeps its tiles, stamp and versions until
    /// it is let go of, then reads alike from the bytes; its copies share it, and one changed
    /// later is its own again.
    #[test]
    fn a_picture_backed_by_its_packed_bytes_can_be_let_go_of_and_reads_alike() {
        let mut r = Raster::new(300, 200);
        r.paste_any(-10, 20, 2, 1, &[1, 2, 3, 255, 4, 5, 6, 128]);
        r.paste(250, 150, 3, 1, &[7, 8, 9, 255, 0, 0, 0, 0, 10, 11, 12, 200]);
        let (at, mut px) = r.cropped().unwrap();
        for p in px.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        let t = crate::texture::Texture { width: at.width() as u16, height: at.height() as u16, pixels: px };
        let bytes = Arc::new(crate::texture::encode(&t).unwrap());
        let source = PackedSource { bytes, at: (at.x0, at.y0), area: (at.width(), at.height()) };
        let backed = r.backed(source.clone());
        let copy = backed.clone();
        let p = backed.packed_part().unwrap();
        assert!(backed.is_unpacked() && p.unpacked_bytes() == 2 * TILE_BYTES as u64);
        assert_eq!(backed.stamp(), r.stamp());
        assert_eq!(backed.tile_version_at(3, 2), r.tile_version_at(3, 2), "the same tiles: nothing sent again");
        assert!(backed == r && copy.shares_all(&backed) && backed.has_beyond() && !backed.is_clear());
        assert!(Arc::ptr_eq(&backed.backed(source).packed_part().unwrap(), &p), "packed already: as it is");
        assert!(p.let_go());
        assert!(!copy.is_unpacked());
        assert_eq!(copy.pixel_at(-10, 20), [1, 2, 3, 255]);
        assert_eq!(copy.pixel_at(-9, 20), [4, 5, 6, 128]);
        assert_eq!(backed.read_rect(IRect::new(250, 150, 253, 151)), [7, 8, 9, 255, 0, 0, 0, 0, 10, 11, 12, 200]);
        assert!(backed == r);
        let mut changed = copy.clone();
        changed.paste(0, 0, 1, 1, &[1, 1, 1, 255]);
        assert!(changed.packed_part().is_none() && changed.stamp() != r.stamp());
        assert_eq!(changed.pixel_at(-10, 20), [1, 2, 3, 255]);
    }

    /// A packed picture let go of reads the same when it is unpacked again; one the system had no
    /// memory for reads clear and stays packed, to be tried again, nothing of it lost.
    /// A picture drawn when wanted is drawn the first time it is read (once for all its copies),
    /// counts as painted before, and is drawn again alike after it was let go of.
    #[test]
    fn a_drawn_picture_is_drawn_when_first_read_and_again_after_it_was_let_go() {
        let draws = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = Arc::clone(&draws);
        let r = Raster::drawn(
            200,
            100,
            false,
            None,
            Arc::new(move |w, h| {
                counted.fetch_add(1, Ordering::Relaxed);
                let mut out = Raster::new(w, h);
                out.paste(150, 50, 2, 1, &[9, 8, 7, 255, 9, 8, 7, 255]);
                out
            }),
        );
        let copy = r.clone();
        assert!(!r.is_unpacked() && !r.is_clear() && r.stamp() != 0);
        assert_eq!(draws.load(Ordering::Relaxed), 0, "nothing drawn yet");
        assert_eq!(copy.pixel(151, 50), [9, 8, 7, 255]);
        assert!(r.is_unpacked());
        assert_eq!(r.pixel(150, 50), [9, 8, 7, 255]);
        assert_eq!(draws.load(Ordering::Relaxed), 1, "drawn once for both");
        let p = r.packed_part().unwrap();
        assert_eq!((p.packed_bytes(), p.unpacked_bytes()), (0, TILE_BYTES as u64));
        assert!(p.let_go());
        assert_eq!(p.unpacked_bytes(), 200 * 100 * 4, "about its size while it isn't drawn");
        assert_eq!(r.read_rect(IRect::new(150, 50, 152, 51)), [9, 8, 7, 255, 9, 8, 7, 255]);
        assert_eq!(draws.load(Ordering::Relaxed), 2);
    }

    /// Reading a packed picture pixel by pixel (as an export scales it down, or a thumbnail is
    /// made) is about as quick as reading one of its own: the tiles are taken once a loop, not
    /// once a pixel (a lock and a count each, which made a save's thumbnail of an opened project
    /// slower than a first save's).
    #[test]
    fn a_packed_picture_reads_pixel_by_pixel_as_quickly_as_its_own() {
        let side = 1024u16;
        let px: Vec<u8> =
            (0..usize::from(side) * usize::from(side)).flat_map(|i| [(i % 251) as u8, 3, 7, 255]).collect();
        let bytes = crate::texture::encode(&crate::texture::Texture { width: side, height: side, pixels: px }).unwrap();
        let area = (u32::from(side), u32::from(side));
        let packed = Raster::packed(area.0, area.1, PackedSource { bytes: Arc::new(bytes), at: (0, 0), area });
        let own = {
            let mut r = packed.clone();
            r.paste(0, 0, 1, 1, &[1, 3, 7, 255]);
            r
        };
        let sum = |r: &Raster| {
            let started = std::time::Instant::now();
            let mut s = 0u64;
            for y in 0..area.1 {
                for x in 0..area.0 {
                    s += u64::from(r.pixel(x, y)[0]);
                }
            }
            (started.elapsed(), s)
        };
        let _ = sum(&packed);
        let (mut a, mut b) = (std::time::Duration::MAX, std::time::Duration::MAX);
        for _ in 0..3 {
            let ((ta, sa), (tb, sb)) = (sum(&packed), sum(&own));
            // (its own picture has one pixel changed: 0 there in the packed one, 1 in its own)
            assert_eq!(sa + 1, sb + u64::from(packed.pixel(0, 0)[0]));
            a = a.min(ta);
            b = b.min(tb);
        }
        println!(
            "a million pixels read one at a time: packed {:.1} ms, its own {:.1} ms",
            a.as_secs_f64() * 1e3,
            b.as_secs_f64() * 1e3
        );
        assert!(a < b * 2 + std::time::Duration::from_millis(5), "{a:?} against {b:?}");
    }

    /// Clear pictures of one size share one list of tiles until one is painted, which then has
    /// its own (the others stay clear).
    #[test]
    fn clear_pictures_share_their_tiles_until_painted() {
        let (mut a, b) = (Raster::new(1920, 1080), Raster::new(1920, 1080));
        assert!(Arc::ptr_eq(&a.tiles, &b.tiles) && a.shares_all(&b) && a == b);
        a.paste(10, 10, 1, 1, &[1, 2, 3, 255]);
        assert!(!Arc::ptr_eq(&a.tiles, &b.tiles));
        assert!(b.is_clear() && b.tile(0, 0).is_none() && a.tile(0, 0).is_some());
        assert!(Arc::ptr_eq(&b.tiles, &Raster::new(1900, 1050).tiles), "the same grid of tiles");
        // ten thousand clear pictures of a large canvas hold one list, a list of their own grid's
        // (looked at by the lists themselves: other tests' clear pictures share these lists too,
        // so how many hold one changes as they run)
        let many: Vec<Raster> = (0..10_000).map(|_| Raster::new(16_000, 16_000)).collect();
        assert!(many.windows(2).all(|w| Arc::ptr_eq(&w[0].tiles, &w[1].tiles)));
        assert!(many.iter().all(|m| !Arc::ptr_eq(&m.tiles, &b.tiles)));
        assert!(many.iter().all(|m| (m.cols, m.rows) == (250, 250) && m.tiles.len() == 62_500));
    }

    #[test]
    fn a_packed_picture_let_go_or_refused_unpacks_again_whole() {
        let (w, h) = (90u16, 70u16);
        let px: Vec<u8> = (0..usize::from(w) * usize::from(h)).flat_map(|i| [(i % 13) as u8 * 9, 0, 50, 255]).collect();
        let bytes = crate::texture::encode(&crate::texture::Texture { width: w, height: h, pixels: px }).unwrap();
        let packed = Raster::packed(100, 80, PackedSource { bytes: Arc::new(bytes), at: (3, 4), area: (90, 70) });
        let p = packed.packed_part().unwrap();
        let whole = packed.read_rect(packed.bounds());
        let version = packed.tile_version(0, 0);
        assert!(p.let_go() && !packed.is_unpacked());
        assert!(!p.let_go());
        assert_eq!(packed.read_rect(packed.bounds()), whole);
        assert!(packed.is_unpacked());
        // (its tiles are new ones: the GPU sends them again)
        assert_ne!(packed.tile_version(0, 0), version);
        // tiles read before it let go stay readable
        let held = packed.all_tiles();
        p.let_go();
        assert_eq!(held.iter().flatten().count(), 4);
        // no memory: clear this once, still packed, whole the next time
        crate::memory::refuse_over_here(Some(1000));
        let refusals = crate::unpack::short_of_memory();
        assert_eq!(packed.pixel(10, 10), [0; 4]);
        assert!(!packed.is_unpacked() && crate::unpack::short_of_memory() > refusals);
        // nor does it change meanwhile: the clear picture it reads as would take its place
        let mut painted = packed.clone();
        assert!(!painted.is_readable() && painted.tile_mut(0, 0).is_none());
        painted.set_tile(0, 0, None);
        painted.set_tile_at(0, 0, packed.tile_at(0, 0));
        painted.drop_clear_tiles();
        crate::memory::refuse_over_here(None);
        assert_eq!(packed.read_rect(packed.bounds()), whole);
        assert_eq!(painted.read_rect(painted.bounds()), whole);
        assert!(painted.is_readable() && painted.tile_mut(0, 0).is_some());
    }

    /// Pixels past the canvas are kept within its reach (the canvas grown on every side as far as
    /// keeps the whole within what a saved picture may hold), read, cropped, copied and compared
    /// with the rest; what works on the canvas alone never sees them.
    #[test]
    fn pixels_past_the_canvas_are_kept_within_its_reach() {
        // the reach of a canvas 1984 x 1080: 1294 each way (4572 x 3668 within 4096 x 4096 pixels)
        let mut r = Raster::new(1984, 1080);
        let reach = r.reach();
        let m = -reach.x0;
        assert_eq!((m, reach), (1294, IRect::new(-1294, -1294, 1984 + 1294, 1080 + 1294)));
        let area = |m: u64| (1984 + 2 * m) * (1080 + 2 * m);
        assert!(area(1294) <= MOST_CONTENT_PIXELS && area(1295) > MOST_CONTENT_PIXELS);
        assert_eq!(Raster::new(4096, 4096).reach(), IRect::from_size(4096, 4096), "nothing past a canvas that large");
        // a square 50 above the top, pasted keeping what falls past the canvas
        let red = [200, 10, 10, 255].repeat(10 * 10);
        r.paste_any(-30, -50, 10, 10, &red);
        assert!(r.has_beyond() && !r.is_clear());
        assert_eq!(r.pixel_at(-25, -45), [200, 10, 10, 255]);
        assert_eq!(r.pixel_at(-25, 45), [0; 4]);
        assert!(r.painted_bounds().is_empty() && r.tile_bounds().is_empty(), "the canvas holds nothing");
        assert_eq!(r.content_bounds(), IRect::new(-30, -50, -20, -40));
        assert_eq!(r.content_tile_bounds(), IRect::new(-64, -64, 0, 0));
        assert_eq!(r.cropped(), Some((IRect::new(-30, -50, -20, -40), red.clone())));
        assert_eq!(r.painted_bytes(), TILE_BYTES as u64);
        // a paste on the canvas alone leaves nothing past it
        let mut cut = Raster::new(1984, 1080);
        cut.paste(-30, -50, 10, 10, &red);
        assert!(!cut.has_beyond() && cut.is_clear());
        // past the reach, a paste keeps nothing; a tile laid past it makes it reach farther, but
        // never past the farthest a reach may go (see the tests of `reach_over` below)
        let mut far = Raster::new(1984, 1080);
        far.paste_any(-1400, 0, 10, 10, &red);
        assert!(far.is_clear() && far.tile_mut_at(-200, 0).is_none());
        // copies share it until one changes; they compare with it
        let copy = r.clone();
        assert!(copy.shares_all(&r) && copy == r && copy.stamp() == r.stamp());
        let mut changed = r.clone();
        changed.paste_any(-30, -50, 1, 1, &[1, 2, 3, 255]);
        assert!(changed != r && !changed.shares_all(&r) && changed.stamp() != r.stamp());
        assert_eq!(r.pixel_at(-30, -50), [200, 10, 10, 255]);
        assert_eq!(changed.bytes_beyond(&r), TILE_BYTES as u64);
        assert_ne!(r, Raster::new(1984, 1080));
        // laid over another picture, merged down, it stays
        let mut lower = Raster::new(1984, 1080);
        lower.composite_over(&r, 1.0);
        assert_eq!(lower.pixel_at(-25, -45), [200, 10, 10, 255]);
        // cleared tiles are let go of; cleared all, nothing is past it
        let mut gone = r.clone();
        gone.paste_any(-30, -50, 10, 10, &[0; 400]);
        gone.drop_clear_tiles();
        assert!(!gone.has_beyond() && gone.is_clear());
        let mut lifted = r.clone();
        lifted.clear_beyond();
        assert!(!lifted.has_beyond() && lifted.stamp() != r.stamp());
    }

    /// A stroke may paint a quarter of the canvas past each edge: on 1920 × 1080, 480 left and
    /// right and 270 above and below (2880 × 1620, 2.25 times the canvas, where the reach would
    /// be 1308 past each edge, 8 times it); never past the reach (3000 × 3000 reaches 548 past
    /// its edges, less than a quarter, 750), and a canvas of 4096 × 4096 not past it at all.
    #[test]
    fn a_stroke_paints_a_quarter_page_past_each_edge_within_the_reach() {
        let area = stroke_area(1920, 1080);
        assert_eq!(area, IRect::new(-480, -270, 2400, 1350));
        assert_eq!(Raster::new(1920, 1080).stroke_area(), area);
        let times = |r: IRect| f64::from(r.width()) * f64::from(r.height()) / (1920.0 * 1080.0);
        assert!((times(area) - 2.25).abs() < 1e-9, "{}", times(area));
        assert_eq!(reach_of(1920, 1080), IRect::new(-1308, -1308, 1920 + 1308, 1080 + 1308));
        assert!(times(reach_of(1920, 1080)) > 8.0, "{}", times(reach_of(1920, 1080)));
        assert_eq!(reach_of(1920, 1080).intersect(area), area);
        assert_eq!(stroke_area(50, 50), IRect::new(-12, -12, 62, 62));
        assert_eq!(reach_of(3000, 3000), IRect::new(-548, -548, 3548, 3548));
        assert_eq!(stroke_area(3000, 3000), reach_of(3000, 3000));
        assert_eq!(stroke_area(4096, 4096), IRect::from_size(4096, 4096));
        assert_eq!(stroke_area(1, 1), IRect::new(0, 0, 1, 1));
    }

    /// Pixels just past the canvas's right and bottom edges land in its own last tiles (which the
    /// edge cuts through): kept there, read, cropped and sampled as those past it elsewhere, left
    /// out of what reads the canvas alone.
    #[test]
    fn pixels_just_past_the_edge_in_its_last_tiles_are_kept() {
        let mut r = Raster::new(100, 70);
        let blue = [5, 6, 200, 255].repeat(20 * 20);
        let mut cut = r.clone();
        cut.paste(90, 65, 20, 20, &blue);
        assert!(!cut.has_beyond() && cut.content_bounds() == IRect::new(90, 65, 100, 70));
        r.paste_any(90, 65, 20, 20, &blue);
        assert!(r.has_beyond() && r.beyond_tiles().is_none(), "within its own tiles");
        assert_eq!(r.painted_bounds(), IRect::new(90, 65, 100, 70));
        assert_eq!(r.content_bounds(), IRect::new(90, 65, 110, 85));
        assert_eq!(r.content_tile_bounds(), IRect::new(64, 64, 128, 128));
        assert_eq!(r.pixel_at(105, 80), [5, 6, 200, 255]);
        assert_eq!(r.cropped(), Some((IRect::new(90, 65, 110, 85), blue)));
        assert_eq!(crate::transform::sample(&r, 105.5, 80.5, true), [5.0, 6.0, 200.0, 255.0]);
        assert_eq!(crate::transform::sample(&cut, 105.5, 80.5, true), [0.0; 4]);
    }

    /// A file's picture reaching past the canvas stays packed until wanted (known to reach past it
    /// all the same), then unpacks whole, past the canvas too, and counts every tile it holds.
    #[test]
    fn a_packed_picture_reaching_past_the_canvas_unpacks_whole() {
        let (w, h) = (40u16, 30u16);
        let px: Vec<u8> = (0..usize::from(w) * usize::from(h)).flat_map(|i| [(i % 7) as u8 * 30, 9, 9, 255]).collect();
        let bytes = crate::texture::encode(&crate::texture::Texture { width: w, height: h, pixels: px }).unwrap();
        let packed = Raster::packed(100, 80, PackedSource { bytes: Arc::new(bytes), at: (-20, -10), area: (40, 30) });
        assert!(packed.has_beyond() && !packed.is_unpacked());
        // (blue, green, red in the file)
        assert_eq!(packed.pixel_at(-20, -10), [9, 9, 0, 255]);
        assert_eq!(packed.pixel_at(-19, -10), [9, 9, 30, 255]);
        assert_eq!(packed.pixel(0, 0), [9, 9, ((10 * 40 + 20) % 7) as u8 * 30, 255]);
        assert_eq!(packed.content_bounds(), IRect::new(-20, -10, 20, 20));
        let p = packed.packed_part().unwrap();
        // four tiles: (-1, -1), (0, -1), (-1, 0), (0, 0)
        assert_eq!(p.unpacked_bytes(), 4 * TILE_BYTES as u64);
        let whole = packed.read_rect_any(packed.content_bounds());
        assert!(p.let_go());
        assert_eq!(packed.read_rect_any(packed.content_bounds()), whole);
        // a picture of the canvas alone isn't past it
        let inside = Raster::packed(100, 80, PackedSource { bytes: Arc::new(vec![]), at: (5, 5), area: (10, 10) });
        assert!(!inside.has_beyond());
    }

    /// Every tile `r` holds lies within its reach, and that within the caps.
    fn holds_within_reach(r: &Raster) {
        let reach = r.reach();
        assert!(within_caps(whole_tiles(reach)), "{reach:?}");
        assert_eq!(reach.intersect(IRect::from_size(r.width(), r.height())), IRect::from_size(r.width(), r.height()));
        for &(tx, ty) in r.beyond_tiles().iter().flat_map(|b| b.keys()) {
            assert_eq!(tile_rect(tx, ty).intersect(reach), tile_rect(tx, ty), "({tx}, {ty}) past {reach:?}");
        }
    }

    /// A tile laid farther than a picture's reach (a stroke on a layer moved, turned or scaled
    /// away from the page) makes it reach that far, within 8192 a side and 6144² in all: on
    /// 1920 × 1080, 2560 below the canvas's top (the canvas moved 1600 up), then 5000 left of it.
    /// Past what fits, the reach moves, keeping all the picture holds and its canvas; a tile that
    /// fits no reach holding those is left out, the picture as it was, and counted.
    #[test]
    fn a_reach_grows_and_moves_within_the_caps_keeping_all_it_holds() {
        let mut r = Raster::new(1920, 1080);
        assert_eq!(r.reach(), reach_of(1920, 1080));
        assert!(r.tile_mut_at(10, 40).is_some(), "2560 down");
        assert!(r.reach().y1 >= 41 * 64);
        holds_within_reach(&r);
        // 5000 left: the reach reaching both is past the caps' 6144² (6976 × 3712 holds them)
        assert!(r.tile_mut_at(-79, 5).is_some(), "5000 left");
        holds_within_reach(&r);
        assert!(r.reach().x0 <= -79 * 64 && r.reach().y1 >= 41 * 64);
        // 6000 right of the canvas's left: 11 056 wide with the tile 5000 left, past 8192 a side
        let cut = cut_here();
        let kept = r.clone();
        assert!(r.tile_mut_at(94, 5).is_none(), "6000 right");
        assert!(cut_here() > cut);
        assert!(r == kept);
        holds_within_reach(&r);
        // with the tile on the left gone, it fits: the reach moves right, the tile below kept
        r.set_tile_at(-79, 5, None);
        assert!(r.tile_mut_at(94, 5).is_some(), "6000 right, once nothing is left");
        assert!(r.reach().x1 >= 95 * 64 && r.reach().x0 > -79 * 64);
        assert!(r.tile_at(10, 40).is_some());
        holds_within_reach(&r);
        // set as another picture had it, as an undo puts a tile back: the same
        let mut back = Raster::new(1920, 1080);
        back.set_tile_at(10, 40, r.tile_at(10, 40));
        assert!(back.tile_at(10, 40).is_some() && back.reach().y1 >= 41 * 64);
        // asked for as an area: true when all of it fits
        let mut a = Raster::new(1920, 1080);
        assert!(a.reach_over(IRect::new(0, 2000, 1920, 3000)));
        assert!(a.reach().y1 >= 3000);
        let cut = cut_here();
        assert!(!a.reach_over(IRect::new(-20_000, 0, 20_000, 10)));
        assert!(cut_here() > cut);
        holds_within_reach(&a);
        // a canvas as large as any (4096²) reaches past its own size too
        let mut big = Raster::new(4096, 4096);
        assert_eq!(big.reach(), IRect::from_size(4096, 4096));
        assert!(big.tile_mut_at(64 + 15, 10).is_some(), "1000 right of the largest canvas");
        holds_within_reach(&big);
    }

    /// However far and wide a picture is painted (every tile as far as any reach of a 1920 × 1080
    /// one may go, and of a 4096² one), it holds no more than the caps: 6144² pixels, 144 MiB,
    /// each side 8192 at most. What it was refused is counted.
    #[test]
    fn a_picture_painted_everywhere_holds_no_more_than_the_caps() {
        for (w, h) in [(1920, 1080), (4096, 4096)] {
            let mut r = Raster::new(w, h);
            let farthest = farthest_reach(w, h);
            let cut = cut_here();
            let t = TILE as i32;
            for ty in farthest.y0 / t..farthest.y1 / t {
                for tx in farthest.x0 / t..farthest.x1 / t {
                    if let Some(tile) = r.tile_mut_at(tx, ty) {
                        tile.px.fill(255);
                    }
                }
            }
            holds_within_reach(&r);
            let held = r.painted_bytes();
            let content = r.content_bounds();
            eprintln!(
                "{w} x {h}: holds {} MiB, {} x {} pixels, the reach {:?}; refused {} times",
                held >> 20,
                content.width(),
                content.height(),
                r.reach(),
                cut_here() - cut
            );
            assert!(held <= MOST_REACH_PIXELS * 4, "{w} x {h}: {held}");
            assert!(held >= MOST_REACH_PIXELS * 4 * 9 / 10, "{w} x {h}: filled up to the caps: {held}");
            assert!(content.width() <= MOST_REACH_SIDE && content.height() <= MOST_REACH_SIDE);
            assert!(u64::from(content.width()) * u64::from(content.height()) <= MOST_REACH_PIXELS);
            assert!(cut_here() > cut);
        }
    }

    /// A picture reaching farther than its size gives keeps all of it moved out of memory (an undo
    /// step's) and read back, saved as a file's picture and read back, and in its copies.
    #[test]
    fn a_picture_reaching_farther_comes_back_whole_from_a_file() {
        let dir = std::env::temp_dir().join(format!("tooncraft-reach-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut r = Raster::new(1920, 1080);
        let band: Vec<u8> = (0..100 * 40).flat_map(|i| [(i % 251) as u8, 40, 90, 255]).collect();
        // 2600 below the top and 3000 left: past the reach of 1920 × 1080 (1308 each way)
        r.reach_over(IRect::new(-3000, 0, 1920, 2700));
        r.paste_any(-3000, 2600, 100, 40, &band);
        r.paste_any(500, 500, 100, 40, &band);
        let whole = r.content_bounds();
        assert_eq!(whole, IRect::new(-3000, 500, 600, 2640));
        let pixels = r.read_rect_any(whole);
        // moved out of memory and read back
        let s = r.stored(&dir.join("1.dvtx")).unwrap();
        assert!(s.is_stored());
        assert_eq!((s.content_bounds(), s.read_rect_any(whole)), (whole, pixels.clone()));
        // packed as a file's picture is, and read back
        let (at, mut px) = r.cropped().unwrap();
        for p in px.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        let (tw, th) = (u16::try_from(at.width()).unwrap(), u16::try_from(at.height()).unwrap());
        let bytes = crate::texture::encode(&crate::texture::Texture { width: tw, height: th, pixels: px }).unwrap();
        let source = PackedSource { bytes: Arc::new(bytes), at: (at.x0, at.y0), area: (at.width(), at.height()) };
        let read = Raster::packed(1920, 1080, source);
        assert!(read.reach().x0 <= -3000 && read.reach().y1 >= 2640, "{:?}", read.reach());
        assert_eq!(read.known_bounds().intersect(whole), whole);
        assert_eq!((read.content_bounds(), read.read_rect_any(whole)), (whole, pixels));
        holds_within_reach(&read);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
