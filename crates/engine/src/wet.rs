//! The wet mix: a patch of colour a brush carries, over its stamp's own square.
//!
//! The stamps one pen sample lays go down together. First the patch is renewed at the last of them:
//! the picture under that stamp is taken up into what the patch held, as far as the stamp isn't wet
//! (a wet brush's pick-up laid over what it held, a smudge's mixed with it), and the result is
//! pulled toward the brush's own colour by the stamp's attack. A stroke's first stamps take the
//! picture up as it is. Then the stamps are laid in passes of a run of them (how many from how far
//! apart they are and the brush's spacing, see [`passes`]): a pass's stamps cover the layer
//! together, as far as their shapes, opacity and the strength say, and the pass mixes the patch
//! into it once, in the colour the latest of them reaching a pixel gives it; the patch goes from
//! the old one to the renewed one along the stamps (slowly at first). A pass of one stamp is that
//! stamp mixed in on its own. All in linear light on premultiplied values, so transparency is
//! carried as well as colour and nothing is made out of nothing; on a layer whose transparency is
//! locked only the colours move.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::brush::Dab;
use crate::brush::atlas::ShapeCell;
use crate::colour::Rgba;
use crate::geom::IRect;
use crate::paint::{Look, SHARED_FROM, each_shared, sharing};
use crate::raster::{Raster, TILE, TILE_BYTES};

/// The most cells a patch has a side.
const MOST_CELLS: usize = 2049;

/// The work the wet mix was asked for on one thread (see [`work_here`]), whichever threads shared
/// it: the runs of stamps it laid (a pen sample's each), their stamps, the passes they went down in
/// and the pixels those passes mixed a colour into (a sample of the patch each). What a stroke cost,
/// told apart from how long a machine took over it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WetWork {
    pub runs: u64,
    pub stamps: u64,
    pub passes: u64,
    pub mixed: u64,
}

impl WetWork {
    /// The work done since `earlier` (this thread's, read before).
    pub fn since(self, earlier: WetWork) -> WetWork {
        WetWork {
            runs: self.runs.saturating_sub(earlier.runs),
            stamps: self.stamps.saturating_sub(earlier.stamps),
            passes: self.passes.saturating_sub(earlier.passes),
            mixed: self.mixed.saturating_sub(earlier.mixed),
        }
    }
}

// (const already: the lint misreads the Android target's thread locals)
#[allow(clippy::missing_const_for_thread_local)]
mod per_thread {
    use std::cell::Cell;

    thread_local! {
        /// This thread's [`WetWork`](super::WetWork): runs, stamps, passes, pixels mixed.
        pub(super) static WORK: Cell<[u64; 4]> = const { Cell::new([0; 4]) };
    }
}

use per_thread::WORK;

/// The work the wet mix was asked for on this thread so far.
pub fn work_here() -> WetWork {
    let [runs, stamps, passes, mixed] = WORK.with(Cell::get);
    WetWork { runs, stamps, passes, mixed }
}

/// A patch over a stamp's own square (−1 … 1 each way, turned and stretched with the stamp):
/// premultiplied linear RGBA, `n` cells a side.
#[derive(Clone, Debug)]
struct Patch {
    n: usize,
    px: Vec<[f32; 4]>,
}

impl Patch {
    /// The colour at (`u`, `v`) of the stamp's square, between its cells; clear outside it.
    fn at(&self, u: f32, v: f32) -> [f32; 4] {
        if !(u.abs() <= 1.0 && v.abs() <= 1.0) || self.n == 0 {
            return [0.0; 4];
        }
        let n = self.n as f32;
        let fx = ((u + 1.0) / 2.0 * n - 0.5).clamp(0.0, n - 1.0);
        let fy = ((v + 1.0) / 2.0 * n - 0.5).clamp(0.0, n - 1.0);
        let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.n - 1), (y0 + 1).min(self.n - 1));
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        let cell = |x: usize, y: usize| self.px.get(y * self.n + x).copied().unwrap_or([0.0; 4]);
        let top = mix(cell(x0, y0), cell(x1, y0), tx);
        let bottom = mix(cell(x0, y1), cell(x1, y1), tx);
        mix(top, bottom, ty)
    }
}

/// `a` going to `b` by `t`, part by part.
fn mix(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let mut out = a;
    for (o, b) in out.iter_mut().zip(b) {
        *o += (b - *o) * t;
    }
    out
}

/// `a` times `k`, part by part.
fn scaled(a: [f32; 4], k: f32) -> [f32; 4] {
    a.map(|v| v * k)
}

/// `a` plus `b`, part by part.
fn sum(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let mut out = a;
    for (o, b) in out.iter_mut().zip(b) {
        *o += b;
    }
    out
}

/// sRGB to linear light and back.
fn linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn gamma(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// An sRGB byte in linear light, worked out once for each.
fn linear_byte(v: u8) -> f32 {
    static TABLE: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| std::array::from_fn(|i| linear(i as f32 / 255.0)));
    table.get(usize::from(v)).copied().unwrap_or(0.0)
}

/// A stored pixel (premultiplied sRGB bytes) as premultiplied linear light.
fn to_linear(p: [u8; 4]) -> [f32; 4] {
    // (an opaque pixel's from the table: the same values)
    if p[3] == 255 {
        return [linear_byte(p[0]), linear_byte(p[1]), linear_byte(p[2]), 1.0];
    }
    let a = f32::from(p[3]) / 255.0;
    if a <= 0.0 {
        return [0.0; 4];
    }
    let c = |v: u8| linear((f32::from(v) / 255.0 / a).min(1.0)) * a;
    [c(p[0]), c(p[1]), c(p[2]), a]
}

/// Premultiplied linear light back to stored bytes.
fn to_bytes(p: [f32; 4]) -> [u8; 4] {
    let a = p[3].clamp(0.0, 1.0);
    let byte = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    if a <= 0.0 {
        return [0; 4];
    }
    let c = |v: f32| byte(gamma((v / a).clamp(0.0, 1.0)) * a);
    [c(p[0]), c(p[1]), c(p[2]), byte(a)]
}

/// Where a canvas point (`dx`, `dy`) from `dab`'s middle falls in its own square (−1 … 1 each way).
fn local(dab: &Dab, (cos, sin): (f32, f32), dx: f32, dy: f32) -> (f32, f32) {
    let r = dab.radius.max(1e-4);
    let h = r * dab.aspect.clamp(1e-3, 1.0);
    ((dx * cos + dy * sin) / r, (-dx * sin + dy * cos) / h)
}

/// The patch a brush carries along a stroke, the brush's own colour it is pulled toward, and
/// whether it smears (a smudge: the pick-up mixed with what it held, not laid over it); where it
/// lays besides the picture's stroke area (see [`WetMix::also_within`]).
#[derive(Clone, Debug)]
pub(crate) struct WetMix {
    patch: Option<Patch>,
    reservoir: [f32; 4],
    smearing: bool,
    also: IRect,
}

impl WetMix {
    /// A wet brush's mix, pulled toward `colour` by its attack.
    pub(crate) fn brush(colour: Rgba) -> WetMix {
        let c = colour.clamped();
        WetMix {
            patch: None,
            reservoir: [linear(c.r), linear(c.g), linear(c.b), 1.0],
            smearing: false,
            also: IRect::EMPTY,
        }
    }

    /// A smudge's mix: it smears and has no colour of its own.
    pub(crate) fn smudge() -> WetMix {
        WetMix { patch: None, reservoir: [0.0, 0.0, 0.0, 1.0], smearing: true, also: IRect::EMPTY }
    }

    /// It lays within `area` too (in the picture's own pixels, within its reach) besides the
    /// picture's stroke area (see [`crate::paint::StrokePaint::also_within`]).
    pub(crate) fn also_within(&mut self, area: IRect) {
        self.also = self.also.union(area);
    }

    /// The patch renewed at `dab` on `picture`: what is under the stamp taken into what it held
    /// (a big stamp's rows shared among threads).
    fn renew(&self, picture: &Raster, look: &Look, dab: &Dab) -> Patch {
        let reach = look.reach(dab.radius).max(0.5);
        let n = ((2.0 * reach).ceil() as usize + 1).clamp(1, MOST_CELLS);
        let (sin, cos) = dab.angle.sin_cos();
        let r = dab.radius.max(1e-4);
        let h = r * dab.aspect.clamp(1e-3, 1.0);
        // what is under it past the canvas too, as far as the picture may hold pixels
        let area = picture.reach();
        let pixels = picture.reader();
        let wet = dab.wet.clamp(0.0, 1.0);
        let attack = dab.attack.clamp(0.0, 1.0);
        let row = |j: usize, out: &mut [[f32; 4]]| {
            let v = -1.0 + (2 * j + 1) as f32 / n as f32;
            for (i, cell) in out.iter_mut().enumerate() {
                let u = -1.0 + (2 * i + 1) as f32 / n as f32;
                let (x, y) = (dab.x + cos * u * r - sin * v * h, dab.y + sin * u * r + cos * v * h);
                let (xi, yi) = (x.floor() as i64, y.floor() as i64);
                let inside = xi >= i64::from(area.x0)
                    && yi >= i64::from(area.y0)
                    && xi < i64::from(area.x1)
                    && yi < i64::from(area.y1);
                let under = if inside { to_linear(pixels.at(xi, yi)) } else { [0.0; 4] };
                let taken = match &self.patch {
                    // the first: what is under it, as it is
                    None => under,
                    // a smudge mixes what it held with what is under it
                    Some(held) if self.smearing => mix(under, held.at(u, v), wet),
                    // a wet brush lays what it picks up over what it held
                    Some(held) => {
                        let picked = scaled(under, 1.0 - wet);
                        sum(picked, scaled(held.at(u, v), 1.0 - picked[3]))
                    }
                };
                *cell = mix(taken, self.reservoir, attack);
            }
        };
        let mut px = vec![[0.0f32; 4]; n * n];
        let threads = sharing(n, n * n >= SHARED_FROM);
        if threads <= 1 {
            for (j, out) in px.chunks_mut(n).enumerate() {
                row(j, out);
            }
        } else {
            let rows: Vec<Mutex<&mut [[f32; 4]]>> = px.chunks_mut(n).map(Mutex::new).collect();
            each_shared(rows.len(), threads, |j| {
                if let Some(Ok(mut out)) = rows.get(j).map(Mutex::lock) {
                    row(j, &mut out);
                }
            });
        }
        Patch { n, px }
    }

    /// Lays the stamps one pen sample gave on `target` (the second brush's left out): renews the
    /// patch at the last of them, then mixes it into the picture under them at `strength` (0..1),
    /// a pass of a run of them at a time. Returns the pixels changed.
    pub(crate) fn lay(
        &mut self,
        target: &mut Raster,
        look: &Look,
        dabs: &[Dab],
        strength: f32,
        keep_alpha: bool,
    ) -> IRect {
        let dabs: Vec<&Dab> =
            dabs.iter().filter(|d| !d.second && d.x.is_finite() && d.y.is_finite() && d.radius.is_finite()).collect();
        let Some(last) = dabs.last() else { return IRect::EMPTY };
        let after = self.renew(target, look, last);
        let before = self.patch.take().unwrap_or_else(|| after.clone());
        let steps = dabs.iter().zip(dabs.iter().skip(1)).map(|(a, b)| (b.x - a.x).hypot(b.y - a.y)).sum::<f32>();
        let apart = steps / dabs.len().saturating_sub(1).max(1) as f32;
        let passes = passes(dabs.len(), apart, look.spacing());
        let changed = lay_all(target, self.also, look, &dabs, (&before, &after), strength, keep_alpha, passes);
        self.patch = Some(after);
        changed
    }
}

/// How many passes the wet mix lays `marks` stamps in, `apart` pixels apart on average, for a brush
/// spaced `spacing` (a share of its size): max(1, ⌊max(apart × spacing, 1) × marks ÷
/// max(apart ÷ 2, 10)⌋), never more than the stamps. Stamps a pixel apart go ten a pass; spread
/// out, fewer, down to one.
fn passes(marks: usize, apart: f32, spacing: f32) -> usize {
    let apart = if apart.is_finite() { apart.max(0.0) } else { 0.0 };
    let spacing = if spacing.is_finite() { spacing.max(0.0) } else { 0.0 };
    let p = (apart * spacing).max(1.0) * marks as f32 / (apart / 2.0).max(10.0);
    (p as usize).clamp(1, marks.max(1))
}

/// A stamp ready to be laid: how far its patch has gone from the old one to the new, how strongly
/// it mixes, and where it can reach.
struct Ready<'a> {
    dab: &'a Dab,
    area: IRect,
    cos: f32,
    sin: f32,
    cell: Option<Arc<ShapeCell>>,
    k0: f32,
    t: f32,
    /// The pass it is laid in.
    pass: usize,
    /// How far from its middle along its own axes (in its square's units, −1 … 1) its shape can
    /// lay anything: a little past the square, for a round's soft rim; and how far as the length
    /// of (u, v) (see [`Look::round_reach`]).
    support: f32,
    round: f32,
}

/// What is left showing of a pixel under the stamps after it, below which what lies under them
/// (earlier stamps, the picture) can no longer change its stored value.
const COVERED: f32 = 1e-4;

/// Lays `dabs` in order in `passes` runs of them (as even as they divide), the patch going from
/// `before` to `after` along them (slowly at first): a run's stamps cover the picture together
/// (each laid over those before it), as far as their shapes, their opacity and `strength` say, and
/// the run mixes the patch into `target` once, in the colour its latest stamp reaching a pixel
/// gives it there. Worked out pixel by pixel, all the stamps at once: each pixel is read and stored
/// once, its stamps taken from the last back, stopping once those after hide what is under them (a
/// stamp a pixel apart on a big brush covers what the ones before laid); tiles shared among
/// threads. With a run a stamp, the same pixels as laying stamp after stamp. Laid within the
/// picture's stroke area and `also` (within its reach). Returns the pixels changed.
fn lay_all(
    target: &mut Raster,
    also: IRect,
    look: &Look,
    dabs: &[&Dab],
    (before, after): (&Patch, &Patch),
    strength: f32,
    keep_alpha: bool,
    passes: usize,
) -> IRect {
    let count = dabs.len();
    let passes = passes.clamp(1, count.max(1));
    let n = count as f32;
    // (past the canvas too, a quarter of it past each edge, and where the page's lies on a moved
    // layer)
    let bounds = target.stroke_area().union(also.intersect(target.reach()));
    let strength = strength.clamp(0.0, 1.0);
    let stamps: Vec<Ready> = dabs
        .iter()
        .enumerate()
        .filter_map(|(i, &dab)| {
            let k0 = strength * dab.flow.max(0.0);
            if k0 <= 0.0 {
                return None;
            }
            let reach = look.reach(dab.radius).max(0.5);
            let area = IRect::new(
                (dab.x - reach).floor() as i32,
                (dab.y - reach).floor() as i32,
                (dab.x + reach).ceil() as i32 + 1,
                (dab.y + reach).ceil() as i32 + 1,
            )
            .intersect(bounds);
            if area.is_empty() {
                return None;
            }
            let (sin, cos) = dab.angle.sin_cos();
            let r = dab.radius.max(1e-4);
            let t = ((i + 1) as f32 / n).powi(3);
            let (support, round) = ((r + 2.0) / r, look.round_reach(dab.radius));
            let pass = i * passes / count;
            Some(Ready { dab, area, cos, sin, cell: look.cell(dab), k0, t, pass, support, round })
        })
        .collect();
    let reach = stamps.iter().fold(IRect::EMPTY, |u, s| u.union(s.area));
    // each tile the stamps reach: the stamps reaching it, in order, and the tile as it is (a
    // locked transparency keeps a clear tile clear)
    let jobs: Vec<TileJob> = crate::raster::tiles_over(reach)
        .filter_map(|(tx, ty)| {
            let rect = crate::raster::tile_rect(tx, ty);
            let here: Vec<u32> = (0..stamps.len() as u32)
                .filter(|&i| stamps.get(i as usize).is_some_and(|s| reaches(s, rect)))
                .collect();
            let old = target.tile_at(tx, ty);
            (!here.is_empty() && !(keep_alpha && old.is_none())).then_some(TileJob { tx, ty, here, old })
        })
        .collect();
    let laid: Vec<Mutex<TileLaid>> = jobs.iter().map(|_| Mutex::new(None)).collect();
    let pixels = reach.width() as usize * reach.height() as usize;
    let threads = sharing(jobs.len(), pixels >= SHARED_FROM);
    let mixed = AtomicU64::new(0);
    let job = |k: usize| {
        if let (Some(j), Some(Ok(mut out))) = (jobs.get(k), laid.get(k).map(Mutex::lock)) {
            let (tile, n) = lay_tile(j, &stamps, look, (before, after), keep_alpha);
            *out = tile;
            mixed.fetch_add(n, Ordering::Relaxed);
        }
    };
    if threads <= 1 {
        (0..jobs.len()).for_each(job);
    } else {
        each_shared(jobs.len(), threads, job);
    }
    WORK.with(|w| {
        let [runs, laid, passed, mixed_in] = w.get();
        w.set([runs + 1, laid + count as u64, passed + passes as u64, mixed_in + mixed.load(Ordering::Relaxed)]);
    });
    let mut changed = IRect::EMPTY;
    for (j, slot) in jobs.iter().zip(laid) {
        let Ok(Some((px, rect))) = slot.into_inner() else { continue };
        if let Some(tile) = target.tile_mut_at(j.tx, j.ty) {
            tile.px.copy_from_slice(&px);
            changed = changed.union(rect);
        }
    }
    if !changed.is_empty() && changed.intersect(target.bounds()) != changed {
        target.note_past_edge();
    }
    changed
}

/// One tile's part in [`lay_all`]: the stamps reaching it (indices, in order) and the tile as it
/// was (none: clear).
struct TileJob {
    tx: i32,
    ty: i32,
    here: Vec<u32>,
    old: Option<Arc<crate::raster::Tile>>,
}

/// A tile's new pixels and those laid, or none (see [`lay_tile`]).
type TileLaid = Option<(Box<[u8]>, IRect)>;

/// A row of a tile being laid (see [`lay_tile`]), pixel by pixel: what the passes mixed in so far
/// lay (premultiplied, each pass's part weighed by what the passes after it leave showing), what
/// they leave showing of what is under them, and whether any laid anything; and for the pass being
/// laid, what its stamps leave uncovered and its colour once one of them has reached the pixel.
struct Row {
    laid_in: Vec<[f32; 4]>,
    showing: Vec<f32>,
    hit: Vec<bool>,
    own: Vec<f32>,
    colour: Vec<Option<[f32; 4]>>,
    /// The first and last pixels the pass being laid has reached (none: the first past the last).
    reached: (usize, usize),
}

impl Row {
    fn new(side: usize) -> Row {
        Row {
            laid_in: vec![[0.0; 4]; side],
            showing: vec![1.0; side],
            hit: vec![false; side],
            own: vec![1.0; side],
            colour: vec![None; side],
            reached: (usize::MAX, 0),
        }
    }

    fn clear(&mut self) {
        self.laid_in.fill([0.0; 4]);
        self.showing.fill(1.0);
        self.hit.fill(false);
        self.own.fill(1.0);
        self.colour.fill(None);
        self.reached = (usize::MAX, 0);
    }

    /// The pass being laid mixed in once: each pixel its stamps reached goes to its colour as far
    /// as they cover it together (a locked transparency lays the colour over the pixel made
    /// opaque, so the colour's own alpha decides how much it hides). Returns how many pixels it
    /// left hidden, that were not before.
    fn mix_pass(&mut self, keep_alpha: bool) -> usize {
        let (from, to) = std::mem::replace(&mut self.reached, (usize::MAX, 0));
        let mut hidden = 0;
        for j in from..=to {
            let (Some(add), Some(shows), Some(h), Some(own), Some(colour)) = (
                self.laid_in.get_mut(j),
                self.showing.get_mut(j),
                self.hit.get_mut(j),
                self.own.get_mut(j),
                self.colour.get_mut(j),
            ) else {
                continue;
            };
            let Some(c) = colour.take() else { continue };
            let k = 1.0 - std::mem::replace(own, 1.0);
            let keep = if keep_alpha { 1.0 - k * c[3] } else { 1.0 - k };
            *add = sum(*add, scaled(c, k * *shows));
            let open = *shows >= COVERED;
            *shows *= keep;
            *h = true;
            if open && *shows < COVERED {
                hidden += 1;
            }
        }
        hidden
    }
}

/// Whether `s` can lay anything in `rect`: its area meets it, and the round it lays within (as
/// far as its long side reaches) comes near enough.
fn reaches(s: &Ready, rect: IRect) -> bool {
    if s.area.intersect(rect).is_empty() {
        return false;
    }
    let far = s.round * s.dab.radius.max(1e-4) + 1.0;
    let gap = |c: f32, lo: i32, hi: i32| (lo as f32 - c).max(c - hi as f32).max(0.0);
    // (a distance that isn't a number counts as near: better laid than lost)
    let d = gap(s.dab.x, rect.x0, rect.x1).hypot(gap(s.dab.y, rect.y0, rect.y1));
    d.is_nan() || d <= far
}

/// The columns of row `y` (from `x0` to before `x1`) where `s`'s shape can lay anything: those
/// whose middles fall within its support along both of its turned axes, a pixel to spare.
fn span(s: &Ready, y: i32, x0: i32, x1: i32) -> (i32, i32) {
    let dab = s.dab;
    let r = dab.radius.max(1e-4);
    let h = r * dab.aspect.clamp(1e-3, 1.0);
    let dy = y as f32 + 0.5 - dab.y;
    // (u = (dx cos + dy sin) / r and v = (dy cos − dx sin) / h, each within the support: a run
    // of dx; not-a-number bounds nothing)
    let (mut lo, mut hi) = (f32::NEG_INFINITY, f32::INFINITY);
    for (a, b) in [(s.cos / r, dy * s.sin / r), (-s.sin / h, dy * s.cos / h)] {
        if a.abs() < 1e-9 {
            if b.abs() > s.support {
                return (x0, x0);
            }
            continue;
        }
        let (p, q) = ((-s.support - b) / a, (s.support - b) / a);
        lo = lo.max(p.min(q));
        hi = hi.min(p.max(q));
    }
    // and within its round: (a1 dx + b1)² + (a2 dx + b2)² ≤ round², a run of dx too
    if s.round.is_finite() {
        let (a1, b1, a2, b2) = (s.cos / r, dy * s.sin / r, -s.sin / h, dy * s.cos / h);
        let (a, b) = (a1 * a1 + a2 * a2, a1 * b1 + a2 * b2);
        let gap = b * b - a * (b1 * b1 + b2 * b2 - s.round * s.round);
        if gap < 0.0 {
            return (x0, x0);
        }
        let root = gap.sqrt();
        lo = lo.max((-b - root) / a);
        hi = hi.min((-b + root) / a);
    }
    if lo > hi {
        return (x0, x0);
    }
    // (pixel x's middle is at x + 0.5)
    let first = ((dab.x + lo - 0.5).floor() as i32).saturating_sub(1).max(x0);
    let last = ((dab.x + hi - 0.5).ceil() as i32).saturating_add(2).min(x1);
    (first, last.max(first))
}

/// Lays `job`'s stamps on its tile (see [`lay_all`]): the tile's new pixels and those laid, or none
/// where nothing was laid (or a clear tile stays clear); and how many pixels its passes mixed a
/// colour into.
fn lay_tile(
    job: &TileJob,
    stamps: &[Ready],
    look: &Look,
    (before, after): (&Patch, &Patch),
    keep_alpha: bool,
) -> (TileLaid, u64) {
    let (ox, oy) = (job.tx.saturating_mul(TILE as i32), job.ty.saturating_mul(TILE as i32));
    let side = TILE as usize;
    let mut px: Box<[u8]> = job.old.as_ref().map_or_else(|| vec![0; TILE_BYTES].into_boxed_slice(), |t| t.px.clone());
    let grain = look.stamp_grain();
    let rows = job
        .here
        .iter()
        .filter_map(|&i| stamps.get(i as usize))
        .fold(IRect::EMPTY, |u, s| u.union(s.area))
        .intersect(IRect::new(ox, oy, ox + TILE as i32, oy + TILE as i32));
    let mut row = Row::new(side);
    let mut laid = IRect::EMPTY;
    let mut mixed = 0u64;
    for y in rows.y0..rows.y1 {
        row.clear();
        let (mut left, mut right) = (i32::MAX, i32::MIN);
        let mut open = side;
        let py = y as f32 + 0.5;
        let mut pass = None;
        for s in job.here.iter().rev().filter_map(|&i| stamps.get(i as usize)) {
            if y < s.area.y0 || y >= s.area.y1 {
                continue;
            }
            if pass != Some(s.pass) {
                // (the pass after this one mixed in: what it hides needs nothing from before it)
                open = open.saturating_sub(row.mix_pass(keep_alpha));
                if open == 0 {
                    break;
                }
                pass = Some(s.pass);
            }
            let (x0, x1) = span(s, y, s.area.x0.max(ox), s.area.x1.min(ox + TILE as i32));
            let dab = s.dab;
            let dy = py - dab.y;
            for x in x0..x1 {
                let j = (x - ox) as usize;
                let (Some(&shows), Some(own), Some(colour)) =
                    (row.showing.get(j), row.own.get_mut(j), row.colour.get_mut(j))
                else {
                    continue;
                };
                if shows * *own < COVERED {
                    continue;
                }
                let fx = x as f32 + 0.5;
                let dx = fx - dab.x;
                let mut c = look.coverage(dab, s.cell.as_deref(), s.cos, s.sin, dx, dy);
                if c <= 0.0 {
                    continue;
                }
                let (u, v) = local(dab, (s.cos, s.sin), dx, dy);
                c = dab.gradated(c, (u + 1.0) / 2.0);
                if let Some(g) = grain.filter(|_| dab.grain_depth > 0.0) {
                    let (gx, gy) = look.stamp_grain_point(g, dab, (s.cos, s.sin), fx, py);
                    c = crate::brush::blend::grain(look.grain_mode(), c, look.grain_at(g, gx, gy), dab.grain_depth);
                }
                c = dab.bled(c);
                let k = (c * s.k0).min(1.0);
                if k <= 0.0 {
                    continue;
                }
                // (the pass's colour here is its latest stamp's: the first met going back)
                if colour.is_none() {
                    *colour = Some(if s.t >= 1.0 { after.at(u, v) } else { mix(before.at(u, v), after.at(u, v), s.t) });
                    row.reached = (row.reached.0.min(j), row.reached.1.max(j));
                    mixed += 1;
                }
                *own *= 1.0 - k;
                left = left.min(x);
                right = right.max(x);
            }
        }
        row.mix_pass(keep_alpha);
        if left > right {
            continue;
        }
        let start = (y - oy) as usize * side;
        for x in left..=right {
            let j = (x - ox) as usize;
            if !row.hit.get(j).copied().unwrap_or(false) {
                continue;
            }
            let (add, shows) =
                (row.laid_in.get(j).copied().unwrap_or([0.0; 4]), row.showing.get(j).copied().unwrap_or(1.0));
            let at = (start + j) * 4;
            let Some(out) = px.get_mut(at..at + 4).and_then(|p| <&mut [u8; 4]>::try_from(p).ok()) else {
                continue;
            };
            let was = to_linear(*out);
            let now = if keep_alpha {
                // the colours laid over the pixel made opaque, then its alpha laid back on
                let a = was[3];
                if a <= 0.0 {
                    continue;
                }
                let [r, g, b, _] = scaled(sum(add, scaled(scaled(was, 1.0 / a), shows)), a);
                [r, g, b, a]
            } else {
                sum(add, scaled(was, shows))
            };
            *out = to_bytes(now);
        }
        laid = laid.union(IRect::new(left, y, right + 1, y + 1));
    }
    // (a clear tile laid nothing but clear stays without a tile)
    if laid.is_empty() || (job.old.is_none() && px.iter().all(|b| *b == 0)) {
        return (None, mixed);
    }
    (Some((px, laid)), mixed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brush::BrushSettings;

    fn dab(x: f32, wet: f32, attack: f32) -> Dab {
        Dab { wet, attack, ..Dab::round(x, 10.0, 5.0) }
    }

    /// Blue on the left (x < 20), clear beyond.
    fn picture() -> Raster {
        let mut r = Raster::new(80, 20);
        r.paste(0, 0, 20, 20, &[0, 0, 255, 255].repeat(400));
        r
    }

    #[test]
    fn a_smudge_mixes_its_pick_up_and_a_wet_brush_lays_it_over() {
        let look = Look::of(&BrushSettings::new_brush());
        // the patch taken up over the blue, then laid half wet over the clear
        let after = |mut mix: WetMix| {
            let mut layer = picture();
            mix.lay(&mut layer, &look, &[dab(10.0, 0.5, 0.0)], 1.0, false);
            mix.lay(&mut layer, &look, &[dab(50.0, 0.5, 0.0)], 1.0, false);
            layer.pixel(50, 10)
        };
        // a smudge keeps half of what it held: half see-through blue
        let smudged = after(WetMix::smudge());
        assert!(smudged[3].abs_diff(128) <= 1 && smudged[2].abs_diff(128) <= 1, "{smudged:?}");
        // a wet brush picks up nothing from the clear and keeps all it held
        assert_eq!(after(WetMix::brush(Rgba::BLACK)), [0, 0, 255, 255]);
    }

    #[test]
    fn the_attack_pulls_the_patch_toward_the_brushs_colour_in_linear_light() {
        let look = Look::of(&BrushSettings::new_brush());
        let mut layer = Raster::new(40, 20);
        let mut mix = WetMix::brush(Rgba::from_rgb_hex(0xFF0000));
        // the first stamp takes up the clear and pulls half way to red: red at half alpha
        mix.lay(&mut layer, &look, &[dab(10.0, 0.0, 0.5)], 1.0, false);
        let p = layer.pixel(10, 10);
        assert!(p[3].abs_diff(128) <= 1 && p[0].abs_diff(128) <= 1 && p[1] == 0, "{p:?}");
        // a whole attack: the brush's own colour
        let mut mix = WetMix::brush(Rgba::from_rgb_hex(0x00FF00));
        mix.lay(&mut layer, &look, &[dab(30.0, 0.0, 1.0)], 1.0, false);
        assert_eq!(layer.pixel(30, 10), [0, 255, 0, 255]);
    }

    #[test]
    fn a_pen_samples_stamps_go_from_the_old_patch_to_the_new() {
        let look = Look::of(&BrushSettings::new_brush());
        let mut layer = picture();
        let mut mix = WetMix::smudge();
        mix.lay(&mut layer, &look, &[dab(10.0, 1.0, 0.0)], 1.0, false);
        // a dry smudge renewed at the last of four stamps over the clear takes up the clear; the
        // stamps go from the blue it held to that: 1/64, 1/8, 27/64 and all of the way
        let stamps: Vec<Dab> = [30.0, 40.0, 50.0, 60.0].iter().map(|&x| dab(x, 0.0, 0.0)).collect();
        mix.lay(&mut layer, &look, &stamps, 1.0, false);
        let alphas: Vec<u8> = [30, 40, 50, 60].iter().map(|&x| layer.pixel(x, 10)[3]).collect();
        for (got, want) in alphas.iter().zip([251u8, 223, 147, 0]) {
            assert!(got.abs_diff(want) <= 1, "{alphas:?}");
        }
        // stamps of the second brush and stamps that aren't numbers are left out
        let mut l2 = picture();
        let odd = [Dab { second: true, ..dab(50.0, 1.0, 0.0) }, Dab::round(f32::NAN, 1.0, 3.0)];
        assert!(WetMix::smudge().lay(&mut l2, &look, &odd, 1.0, false).is_empty());
        assert_eq!(l2, picture());
    }

    /// The yardstick: `dabs` laid stamp after stamp, each over its whole area, on the picture held
    /// in linear light (stored once at the end, as [`lay_all`] stores it).
    fn lay_each(target: &mut Raster, look: &Look, dabs: &[Dab], (before, after): (&Patch, &Patch), keep_alpha: bool) {
        let (w, h) = (target.width(), target.height());
        let mut work: Vec<[f32; 4]> =
            target.read_rect(target.bounds()).chunks(4).map(|p| to_linear([p[0], p[1], p[2], p[3]])).collect();
        let mut hit = vec![false; work.len()];
        let n = dabs.len() as f32;
        for (i, dab) in dabs.iter().enumerate() {
            let t = ((i + 1) as f32 / n).powi(3);
            let k0 = dab.flow.max(0.0);
            let reach = look.reach(dab.radius).max(0.5);
            let (sin, cos) = dab.angle.sin_cos();
            let cell = look.cell(dab);
            let x0 = (dab.x - reach).floor().max(0.0) as u32;
            let y0 = (dab.y - reach).floor().max(0.0) as u32;
            let x1 = ((dab.x + reach).ceil() as u32 + 1).min(w);
            let y1 = ((dab.y + reach).ceil() as u32 + 1).min(h);
            for y in y0..y1 {
                for x in x0..x1 {
                    let (dx, dy) = (x as f32 + 0.5 - dab.x, y as f32 + 0.5 - dab.y);
                    let c = look.coverage(dab, cell.as_deref(), cos, sin, dx, dy);
                    if c <= 0.0 {
                        continue;
                    }
                    let (u, v) = local(dab, (cos, sin), dx, dy);
                    let k = (dab.bled(dab.gradated(c, (u + 1.0) / 2.0)) * k0).min(1.0);
                    let at = (y * w + x) as usize;
                    let was = work[at];
                    let colour = mix(before.at(u, v), after.at(u, v), t);
                    work[at] = if keep_alpha {
                        let a = was[3];
                        if a <= 0.0 {
                            continue;
                        }
                        let paint = scaled(colour, k);
                        let [r, g, b, _] = scaled(sum(paint, scaled(scaled(was, 1.0 / a), 1.0 - paint[3])), a);
                        [r, g, b, a]
                    } else {
                        mix(was, colour, k)
                    };
                    hit[at] = true;
                }
            }
        }
        for y in 0..h {
            for x in 0..w {
                let at = (y * w + x) as usize;
                if hit[at] {
                    target.paste(x as i32, y as i32, 1, 1, &to_bytes(work[at]));
                }
            }
        }
    }

    /// A big brush's stamps a pixel apart laid all at once, each pixel read and stored once and its
    /// stamps taken from the last back until those hide the rest, come out as laid stamp after
    /// stamp (within a level), for a round and a drawn shape, full and half strength, with
    /// transparency locked or not; and in less time, and ten a pass in less again.
    #[test]
    fn stamps_laid_together_come_out_as_laid_one_by_one() {
        // stripes of red, blue and see-through green, and a clear corner
        let mut base = Raster::new(260, 140);
        for y in 0..140u32 {
            for x in 0..260u32 {
                let p = match (x / 13 + y / 29) % 3 {
                    _ if x > 220 && y < 30 => continue,
                    0 => [230, 20, 20, 255],
                    1 => [20, 20, 230, 255],
                    _ => [0, 100, 0, 128],
                };
                base.paste(x as i32, y as i32, 1, 1, &p);
            }
        }
        let mut drawn = BrushSettings::new_brush();
        drawn.shape = crate::brush::textures::FIRM_ROUND.to_string();
        let (mut slow, mut quick, mut in_runs) =
            (std::time::Duration::ZERO, std::time::Duration::ZERO, std::time::Duration::ZERO);
        for brush in [BrushSettings::new_brush(), drawn] {
            let look = Look::of(&brush);
            for (flow, keep_alpha) in [(1.0, false), (0.5, false), (1.0, true), (0.5, true)] {
                let mut mix = WetMix::smudge();
                let mut layer = base.clone();
                mix.lay(&mut layer, &look, &[Dab { wet: 0.8, ..Dab::round(60.0, 70.0, 45.0) }], 1.0, keep_alpha);
                // 120 stamps a pixel apart, turning and squashing as they go
                let dabs: Vec<Dab> = (0..120)
                    .map(|i| Dab {
                        wet: 0.8,
                        flow,
                        angle: i as f32 * 0.01,
                        aspect: 1.0 - i as f32 * 0.003,
                        ..Dab::round(60.0 + i as f32, 70.0 + i as f32 * 0.3, 45.0)
                    })
                    .collect();
                let refs: Vec<&Dab> = dabs.iter().collect();
                let after = mix.renew(&layer, &look, &dabs[119]);
                let before = mix.patch.clone().unwrap();
                let (mut each, mut tens) = (layer.clone(), layer.clone());
                let at = std::time::Instant::now();
                lay_each(&mut each, &look, &dabs, (&before, &after), keep_alpha);
                slow += at.elapsed();
                let at = std::time::Instant::now();
                let changed =
                    lay_all(&mut layer, IRect::EMPTY, &look, &refs, (&before, &after), 1.0, keep_alpha, refs.len());
                quick += at.elapsed();
                let at = std::time::Instant::now();
                lay_all(
                    &mut tens,
                    IRect::EMPTY,
                    &look,
                    &refs,
                    (&before, &after),
                    1.0,
                    keep_alpha,
                    passes(refs.len(), 1.0, 0.0),
                );
                in_runs += at.elapsed();
                assert!(!changed.is_empty());
                let (a, b) = (layer.read_rect(layer.bounds()), each.read_rect(each.bounds()));
                let worst = a.iter().zip(&b).map(|(p, q)| p.abs_diff(*q)).max().unwrap_or(0);
                let moved = a.iter().zip(base.read_rect(base.bounds())).filter(|(p, q)| *p != q).count();
                assert!(worst <= 1, "{} flow {flow} keep {keep_alpha}: off by {worst}", brush.shape);
                assert!(moved > 10_000, "{moved}");
                // nothing laid outside the pixels it says it changed
                for y in 0..140 {
                    for x in 0..260 {
                        if changed.intersect(IRect::new(x, y, x + 1, y + 1)).is_empty() {
                            assert_eq!(layer.pixel(x as u32, y as u32), base.pixel(x as u32, y as u32));
                        }
                    }
                }
            }
        }
        println!(
            "stamp after stamp {:.1} ms, all at once {:.1} ms, ten a pass {:.1} ms",
            slow.as_secs_f64() * 1e3,
            quick.as_secs_f64() * 1e3,
            in_runs.as_secs_f64() * 1e3
        );
        // (about a third of the time here, on a 45 px brush; far less on the greatest)
        assert!(quick * 2 < slow, "{quick:?} vs {slow:?}");
        // and ten a pass (mixed once a pass), less again: about two fifths on the greatest brush
        assert!(in_runs < quick, "{in_runs:?} vs {quick:?}");
    }

    /// The smudge's greatest stamps (507 px, a picture of a round, a stamp a pixel apart) over
    /// stripes on 1920 × 1080: how long renewing the patch and laying a frame's stamps take, for a
    /// frame's worth of a fast mouse and for a jump across the canvas (`cargo test -p
    /// tooncraft-engine --lib -- --ignored --nocapture big_stamps_measured`).
    #[test]
    #[ignore]
    fn big_stamps_measured() {
        let mut layer = Raster::new(1920, 1080);
        let row: Vec<u8> =
            (0..1920).flat_map(|x| if x / 40 % 2 == 0 { [40, 40, 40, 255] } else { [200, 120, 40, 255] }).collect();
        layer.paste(0, 0, 1920, 1080, &row.repeat(1080));
        let mut b = BrushSettings::new_brush();
        b.shape = crate::brush::textures::FIRM_ROUND.to_string();
        let look = Look::of(&b);
        for count in [1usize, 100, 1200] {
            let mut mix = WetMix::smudge();
            mix.lay(&mut layer, &look, &[Dab { wet: 0.8, ..Dab::round(300.0, 500.0, 253.5) }], 1.0, false);
            let dabs: Vec<Dab> =
                (1..=count).map(|i| Dab { wet: 0.8, ..Dab::round(300.0 + i as f32, 500.0, 253.5) }).collect();
            let refs: Vec<&Dab> = dabs.iter().collect();
            let at = std::time::Instant::now();
            let after = mix.renew(&layer, &look, &dabs[count - 1]);
            let renewed = at.elapsed();
            let before = mix.patch.clone().unwrap();
            let mut each = layer.clone();
            let at = std::time::Instant::now();
            lay_all(&mut each, IRect::EMPTY, &look, &refs, (&before, &after), 1.0, false, count);
            let one_a_pass = at.elapsed();
            let at = std::time::Instant::now();
            lay_all(&mut layer, IRect::EMPTY, &look, &refs, (&before, &after), 1.0, false, passes(count, 1.0, 0.0));
            println!(
                "{count} stamps: patch renewed in {:.1} ms, laid in {:.1} ms ({:.1} ms a stamp a pass)",
                renewed.as_secs_f64() * 1e3,
                at.elapsed().as_secs_f64() * 1e3,
                one_a_pass.as_secs_f64() * 1e3
            );
        }
    }

    /// The wet mix counts the work it was asked for on the thread asking (whichever threads shared
    /// its tiles): 25 big stamps a pixel apart go down in 2 passes, each mixing the pixels its
    /// stamps reach once; laid a stamp a pass, the same stamps mix more (78,298 pixels in 2 passes,
    /// 89,674 in 25: later passes hide much of what earlier ones would mix).
    #[test]
    fn the_wet_mix_counts_its_work_on_the_thread_asking_for_it() {
        let mut layer = Raster::new(600, 400);
        layer.paste(0, 0, 600, 400, &[200, 120, 40, 255].repeat(600 * 400));
        let look = Look::of(&BrushSettings::new_brush());
        let dabs: Vec<Dab> = (0..25).map(|i| Dab { wet: 0.8, ..Dab::round(250.0 + i as f32, 200.0, 150.0) }).collect();
        let at = work_here();
        let mut mix = WetMix::smudge();
        mix.lay(&mut layer, &look, &dabs, 1.0, false);
        let w = work_here().since(at);
        assert_eq!((w.runs, w.stamps, w.passes), (1, 25, 2), "{w:?}");
        // (a pass's stamps reach a round of 150 px and a little more)
        let round = std::f64::consts::PI * 150.0 * 150.0;
        assert!(w.mixed > 0 && (w.mixed as f64) < 2.0 * round * 1.5, "{w:?}");
        // the same stamps a pass each
        let refs: Vec<&Dab> = dabs.iter().collect();
        let after = mix.renew(&layer, &look, &dabs[24]);
        let before = mix.patch.clone().unwrap();
        let at = work_here();
        lay_all(&mut layer, IRect::EMPTY, &look, &refs, (&before, &after), 1.0, false, refs.len());
        let each = work_here().since(at);
        println!("25 stamps of 300 px: {} pixels mixed in 2 passes, {} in 25", w.mixed, each.mixed);
        assert_eq!((each.runs, each.stamps, each.passes), (1, 25, 25), "{each:?}");
        assert!(each.mixed > w.mixed, "{each:?} against {w:?}");
        // another thread's work is its own
        let there = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let at = work_here();
                    WetMix::smudge().lay(&mut layer, &look, &dabs, 1.0, false);
                    work_here().since(at)
                })
                .join()
                .unwrap()
        });
        assert_eq!((there.runs, there.stamps, there.passes), (1, 25, 2), "{there:?}");
        assert_eq!(work_here().since(at), each, "{there:?} counted here");
    }

    #[test]
    fn stamps_go_ten_a_pass_close_together_and_fewer_spread_out() {
        // a pixel apart (no spacing): ten a pass, a short run all in one
        assert_eq!(passes(1200, 1.0, 0.0), 120);
        assert_eq!(passes(25, 1.0, 0.0), 2);
        assert_eq!(passes(5, 1.0, 0.0), 1);
        assert_eq!(passes(1, 0.0, 0.0), 1);
        // spread out: max(30 × 0.1, 1) × 100 / max(15, 10) = 20 passes, five a pass
        assert_eq!(passes(100, 30.0, 0.1), 20);
        // far apart, with wide spacing: a stamp a pass, never fewer stamps than passes
        assert_eq!(passes(12, 20.0, 1.0), 12);
        assert_eq!(passes(100, 40.0, 0.5), 100);
        // nothing that isn't a number makes more
        assert_eq!(passes(0, 1.0, 0.0), 1);
        assert_eq!(passes(40, f32::NAN, f32::INFINITY), 4);
    }

    /// A small smudge spaced wide (a stamp a pass) lays as stamp after stamp; the same stamps a
    /// pixel apart go a run at a time, mixed once a run, and come out close to it but not the same.
    #[test]
    fn a_smudge_with_a_stamp_a_pass_lays_as_stamp_after_stamp() {
        let mut base = Raster::new(300, 60);
        for y in 0..60u32 {
            for x in 0..300u32 {
                let p = if (x / 7 + y / 11) % 2 == 0 { [230, 20, 20, 255] } else { [20, 20, 230, 255] };
                base.paste(x as i32, y as i32, 1, 1, &p);
            }
        }
        for (spacing, step, worst_at_most) in [(1.0, 20.0, 1u8), (0.0, 1.0, 255)] {
            let mut brush = BrushSettings::new_brush();
            brush.spacing = spacing;
            let look = Look::of(&brush);
            let mut mix = WetMix::smudge();
            let mut layer = base.clone();
            mix.lay(&mut layer, &look, &[Dab { wet: 0.8, ..Dab::round(20.0, 30.0, 10.0) }], 1.0, false);
            let dabs: Vec<Dab> =
                (1..=12).map(|i| Dab { wet: 0.8, ..Dab::round(20.0 + i as f32 * step, 30.0, 10.0) }).collect();
            let after = mix.renew(&layer, &look, &dabs[11]);
            let before = mix.patch.clone().unwrap();
            let mut each = layer.clone();
            lay_each(&mut each, &look, &dabs, (&before, &after), false);
            assert!(!mix.lay(&mut layer, &look, &dabs, 1.0, false).is_empty());
            let (a, b) = (layer.read_rect(layer.bounds()), each.read_rect(each.bounds()));
            let worst = a.iter().zip(&b).map(|(p, q)| p.abs_diff(*q)).max().unwrap_or(0);
            assert!(worst <= worst_at_most, "spacing {spacing}: off by {worst}");
            if spacing == 0.0 {
                assert!(worst > 1, "a run of stamps mixed once is not stamp after stamp");
            }
        }
    }

    #[test]
    fn colours_go_to_linear_light_and_back_unchanged() {
        for p in [[0, 0, 0, 0], [255, 255, 255, 255], [128, 64, 32, 255], [60, 30, 10, 128], [10, 200, 90, 200]] {
            let back = to_bytes(to_linear(p));
            for k in 0..4 {
                assert!(back[k].abs_diff(p[k]) <= 1, "{p:?} {back:?}");
            }
        }
    }
}
