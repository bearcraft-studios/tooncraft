//! The effect chain: a layer's painted part taken into a working picture, each effect run on it
//! in turn (growing it where an effect spreads past the layer), and the result put back where
//! the layer is, for the layer's own opacity and blending to draw.
//!
//! The working picture is kept within the render quality's size: a layer larger than that is
//! worked on smaller (the effects' sizes scaled with it) and stretched back at the end.

use std::f32::consts::SQRT_2;

pub use super::blur::gaussian_blur;
use super::floats::{floor, rem_one, rem_six, round_byte};
use super::{EffectKind, StrokeAlign};
use std::sync::Arc;

use crate::geom::{Affine, IRect, Vec2};
use crate::raster::{Raster, TILE, Tile};
use crate::vector::VectorArt;

/// The longest side of the picture effects work on, by render quality (low, medium, high, ultra).
pub const QUALITY_CAPS: [u32; 4] = [512, 1024, 2048, 4096];
/// The render quality a new install starts at (high).
pub const DEFAULT_QUALITY: usize = 2;

/// The longest working side for render quality `quality` (0 low … 3 ultra).
pub fn cap(quality: usize) -> u32 {
    QUALITY_CAPS.get(quality).copied().unwrap_or(2048)
}

/// The Gaussian blur's spread for a radius: σ = 0.27 × radius, for each of its two passes
/// ([`effect_blur`]).
pub const SIGMA_PER_RADIUS: f32 = 0.27;

/// A picture effects work on: premultiplied RGBA (0..1 each), row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct Img {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[f32; 4]>,
}

pub(super) const CLEAR: [f32; 4] = [0.0; 4];

impl Img {
    pub fn new(w: usize, h: usize) -> Img {
        Img { w, h, px: vec![CLEAR; w * h] }
    }

    /// The pixel at `x`, `y`, clear outside.
    pub fn at(&self, x: isize, y: isize) -> [f32; 4] {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h {
            return CLEAR;
        }
        self.px.get(y as usize * self.w + x as usize).copied().unwrap_or(CLEAR)
    }

    /// The pixel at `x`, `y`, the nearest edge pixel outside.
    pub fn clamped(&self, x: isize, y: isize) -> [f32; 4] {
        if self.w == 0 || self.h == 0 {
            return CLEAR;
        }
        let x = x.clamp(0, self.w as isize - 1) as usize;
        let y = y.clamp(0, self.h as isize - 1) as usize;
        self.px.get(y * self.w + x).copied().unwrap_or(CLEAR)
    }

    /// The picture at position `x`, `y` (pixel centres at halves), mixed from the four pixels
    /// round it; clear (or, with `clamp`, the edge) outside.
    pub fn bilinear(&self, x: f32, y: f32, clamp: bool) -> [f32; 4] {
        let (fx, fy) = (x - 0.5, y - 0.5);
        let (x0, y0) = (floor(fx), floor(fy));
        let (tx, ty) = (fx - x0, fy - y0);
        let (x0, y0) = (x0 as isize, y0 as isize);
        let get = |x: isize, y: isize| if clamp { self.clamped(x, y) } else { self.at(x, y) };
        let (a, b, c, d) = (get(x0, y0), get(x0 + 1, y0), get(x0, y0 + 1), get(x0 + 1, y0 + 1));
        let mut out = CLEAR;
        for (i, o) in out.iter_mut().enumerate() {
            let p = |v: [f32; 4]| v.get(i).copied().unwrap_or(0.0);
            let top = p(a) + (p(b) - p(a)) * tx;
            let bottom = p(c) + (p(d) - p(c)) * tx;
            *o = top + (bottom - top) * ty;
        }
        out
    }

    /// This in a picture `pad` pixels larger on every side, the margin clear.
    pub(super) fn padded(&self, (left, top, right, bottom): (usize, usize, usize, usize)) -> Img {
        let mut out = Img::new(self.w + left + right, self.h + top + bottom);
        let (w, sw) = (out.w, self.w);
        in_bands(&mut out.px, w, &|y0, band| {
            for (dy, row) in band.chunks_mut(w.max(1)).enumerate() {
                let Some(y) = (y0 + dy).checked_sub(top).filter(|y| *y < self.h) else { continue };
                if let (Some(src), Some(dst)) = (self.px.get(y * sw..(y + 1) * sw), row.get_mut(left..left + sw)) {
                    dst.copy_from_slice(src);
                }
            }
        });
        out
    }

    /// A picture of `w` × `h` from premultiplied RGBA bytes, row by row (each byte over 255).
    pub(super) fn from_bytes(w: usize, h: usize, bytes: &[u8]) -> Img {
        let mut img = Img::new(w, h);
        in_bands(&mut img.px, w, &|y0, band| {
            let from = bytes.get(y0 * w * 4..).unwrap_or_default();
            for (p, b) in band.iter_mut().zip(from.as_chunks::<4>().0) {
                *p = b.map(byte_value);
            }
        });
        img
    }

    /// The part of `layer` inside `rect` as a working picture, as [`Img::from_bytes`] makes of the
    /// bytes `read_rect` gives, read straight from its tiles; clear where the picture ends.
    pub(super) fn from_raster(layer: &Raster, rect: IRect) -> Img {
        // (what lies past the canvas too)
        let r = rect.intersect(if layer.has_beyond() { layer.reach() } else { layer.bounds() });
        if r != rect {
            // (what the picture doesn't hold: clear)
            if r.is_empty() {
                return Img::new(rect.width() as usize, rect.height() as usize);
            }
            let past = |a: i32, b: i32| usize::try_from(a.saturating_sub(b)).unwrap_or(0);
            let sides = (past(r.x0, rect.x0), past(r.y0, rect.y0), past(rect.x1, r.x1), past(rect.y1, r.y1));
            return Img::from_raster(layer, r).padded(sides);
        }
        let (w, h) = (r.width() as usize, r.height() as usize);
        let mut img = Img::new(w, h);
        let t = TILE as i32;
        in_bands(&mut img.px, w, &|y0, band| {
            for (dy, row) in band.chunks_mut(w.max(1)).enumerate() {
                let y = r.y0 + (y0 + dy) as i32;
                let mut x = r.x0;
                while x < r.x1 {
                    let tx = x.div_euclid(t);
                    let end = ((tx + 1) * t).min(r.x1);
                    let len = (end - x) as usize;
                    let from = ((y.rem_euclid(t) * t + x.rem_euclid(t)) * 4) as usize;
                    let at = (x - r.x0) as usize;
                    // no tile there: clear, as the row starts
                    if let (Some(tile), Some(dst)) = (layer.tile_at(tx, y.div_euclid(t)), row.get_mut(at..at + len)) {
                        for (p, b) in
                            dst.iter_mut().zip(tile.px.get(from..from + len * 4).unwrap_or_default().as_chunks::<4>().0)
                        {
                            *p = b.map(byte_value);
                        }
                    }
                    x = end;
                }
            }
        });
        img
    }

    /// Resized to `w` × `h`: each new pixel the average of what it covers when shrinking, mixed
    /// from its neighbours when growing.
    pub fn resized(&self, w: usize, h: usize) -> Img {
        let (w, h) = (w.max(1), h.max(1));
        if (w, h) == (self.w, self.h) {
            return self.clone();
        }
        let across = resize_axis(self, w, true);
        resize_axis(&across, h, false)
    }
}

/// How each of `n` pixels along an axis `len` long is made when resizing: shrinking, the input
/// pixels it covers (the end ones in part) with their weights, the sum then divided by `k` (the
/// input pixels a pixel); growing, the two input pixels it lies between and how far along.
enum Axis {
    Shrink { k: f32, spans: Vec<Vec<(usize, f32)>> },
    Grow(Vec<(usize, usize, f32)>),
}

impl Axis {
    fn new(len: usize, n: usize) -> Axis {
        let k = len as f32 / n as f32;
        let last = len.saturating_sub(1);
        if k > 1.0 {
            let spans = (0..n)
                .map(|i| {
                    let (a, b) = (i as f32 * k, (i + 1) as f32 * k);
                    let mut span = Vec::new();
                    let mut at = a.floor();
                    while at < b {
                        span.push(((at as usize).min(last), (b.min(at + 1.0) - a.max(at)).max(0.0)));
                        at += 1.0;
                    }
                    span
                })
                .collect();
            Axis::Shrink { k, spans }
        } else {
            Axis::Grow(
                (0..n)
                    .map(|i| {
                        let c = (i as f32 + 0.5) * k - 0.5;
                        let c0 = c.floor();
                        ((c0.max(0.0) as usize).min(last), ((c0 + 1.0).max(0.0) as usize).min(last), c - c0)
                    })
                    .collect(),
            )
        }
    }

    /// Pixel `i` made by `get` (an input pixel by its number).
    fn make(&self, i: usize, get: &impl Fn(usize) -> [f32; 4]) -> [f32; 4] {
        let mut sum = CLEAR;
        match self {
            Axis::Shrink { k, spans } => {
                for &(at, wgt) in spans.get(i).map_or(&[][..], Vec::as_slice) {
                    for (s, v) in sum.iter_mut().zip(get(at)) {
                        *s += v * wgt;
                    }
                }
                for s in &mut sum {
                    *s /= k;
                }
            }
            Axis::Grow(pairs) => {
                if let Some(&(p, q, t)) = pairs.get(i) {
                    for ((s, a), b) in sum.iter_mut().zip(get(p)).zip(get(q)) {
                        *s = a + (b - a) * t;
                    }
                }
            }
        }
        sum
    }
}

/// `img` resized along one axis to `n` pixels.
fn resize_axis(img: &Img, n: usize, across: bool) -> Img {
    let (len, other) = if across { (img.w, img.h) } else { (img.h, img.w) };
    let (w, h) = if across { (n, img.h) } else { (img.w, n) };
    let mut out = Img::new(w, h);
    if len == 0 || other == 0 {
        return out;
    }
    let axis = Axis::new(len, n);
    let iw = img.w;
    in_bands(&mut out.px, w, &|y0, band| {
        for (dy, row) in band.chunks_mut(w.max(1)).enumerate() {
            let y = y0 + dy;
            if across {
                let src = img.px.get(y * iw..(y + 1) * iw).unwrap_or_default();
                let get = |i: usize| src.get(i).copied().unwrap_or(CLEAR);
                for (x, p) in row.iter_mut().enumerate() {
                    *p = axis.make(x, &get);
                }
            } else {
                for (x, p) in row.iter_mut().enumerate() {
                    *p = axis.make(y, &|i| img.px.get(i * iw + x).copied().unwrap_or(CLEAR));
                }
            }
        }
    });
    out
}

/// A byte's value in a working picture (over 255).
fn byte_value(v: u8) -> f32 {
    f32::from(v) / 255.0
}

/// How many threads a large picture is shared among.
fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get()).min(8)
}

/// Runs `f` on bands of `out`'s rows (rows of `w` pixels; `f` is given the band's first row and
/// its pixels), the bands shared among threads when the picture is large. There are more bands
/// than threads, taken in turn, so that threads whose bands hold little take more.
pub(super) fn in_bands<T: Send>(out: &mut [T], w: usize, f: &(dyn Fn(usize, &mut [T]) + Sync)) {
    let _ = bands_of(out, w, &|y0, band| f(y0, band));
}

/// Runs `f` on bands of `out`'s rows as [`in_bands`] does, giving back what it made of each band
/// with the band's first row (in no particular order).
pub(super) fn bands_of<T: Send, R: Send>(
    out: &mut [T],
    w: usize,
    f: &(dyn Fn(usize, &mut [T]) -> R + Sync),
) -> Vec<(usize, R)> {
    bands_from(out, w, 1 << 15, f)
}

/// [`bands_of`], shared among threads from `least` items on.
fn bands_from<T: Send, R: Send>(
    out: &mut [T],
    w: usize,
    least: usize,
    f: &(dyn Fn(usize, &mut [T]) -> R + Sync),
) -> Vec<(usize, R)> {
    let w = w.max(1);
    let rows = out.len() / w;
    let threads = threads();
    if out.len() < least || threads < 2 || rows < 2 {
        return vec![(0, f(0, out))];
    }
    let per = rows.div_ceil(threads * 4).max(1);
    let bands = std::sync::Mutex::new(out.chunks_mut(per * w).enumerate().collect::<Vec<_>>());
    let made = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let next = bands.lock().ok().and_then(|mut b| b.pop());
                    let Some((n, band)) = next else { break };
                    let r = f(n * per, band);
                    if let Ok(mut m) = made.lock() {
                        m.push((n * per, r));
                    }
                }
            });
        }
    });
    made.into_inner().unwrap_or_default()
}

/// Fills `out` (rows of `w` pixels) by `f(x, y)`, the rows shared among threads when large.
fn fill_rows(out: &mut [[f32; 4]], w: usize, f: &(dyn Fn(usize, usize) -> [f32; 4] + Sync)) {
    let w = w.max(1);
    in_bands(out, w, &|y0, band| {
        for (dy, row) in band.chunks_mut(w).enumerate() {
            for (x, p) in row.iter_mut().enumerate() {
                *p = f(x, y0 + dy);
            }
        }
    });
}

/// Each pixel of `img` made from itself by `f`.
fn map_pixels(img: &mut Img, f: &(dyn Fn([f32; 4]) -> [f32; 4] + Sync)) {
    let w = img.w;
    in_bands(&mut img.px, w, &|_, band| {
        for p in band {
            *p = f(*p);
        }
    });
}

/// Unpremultiplied colour of `p` (alpha floored at 2⁻²³) and its alpha.
fn straight(p: [f32; 4]) -> ([f32; 3], f32) {
    let [r, g, b, a] = p;
    let d = a.max(1.0 / 8_388_608.0);
    ([r / d, g / d, b / d], a)
}

/// The blur of the Gaussian Blur and the drop shadow at radius `r`: the Gaussian of σ = 0.27 r
/// run twice over the picture, each time with its edge pixels repeated, so it spreads as one
/// Gaussian of σ = 0.27 √2 r ≈ 0.38 r. A picture of [`LEAST_SENT`] pixels or more goes to the
/// blurrer when there is one (the GPU the canvas draws with), which sums as the processor does.
/// From radius 30 on it is worked out on a smaller picture, within a level of the full-size blur
/// and as quick at any radius (see `shrunk`).
pub fn effect_blur(img: &mut Img, r: f32) {
    let sigma = SIGMA_PER_RADIUS * r;
    let k = super::shrunk::shrink_for(sigma);
    if k > 1 {
        super::shrunk::blur_twice_shrunk(img, sigma, k, &one_gaussian);
        return;
    }
    if super::positive(sigma)
        && img.w.saturating_mul(img.h) >= LEAST_SENT
        && let Some(blurrer) = blurrer()
        && blurrer(img, &blur_weights(sigma), 2)
    {
        return;
    }
    let mut scratch = Vec::new();
    super::blur::gaussian_blur_in(img, sigma, &mut scratch);
    super::blur::gaussian_blur_in(img, sigma, &mut scratch);
}

/// One Gaussian of spread `sigma` over `img`, by the blurrer when it is large enough and there is
/// one (as [`effect_blur`] sends its pictures), else on the processor.
fn one_gaussian(img: &mut Img, sigma: f32) {
    if super::positive(sigma)
        && img.w.saturating_mul(img.h) >= LEAST_SENT
        && let Some(blurrer) = blurrer()
        && blurrer(img, &blur_weights(sigma), 1)
    {
        return;
    }
    super::blur::gaussian_blur_in(img, sigma, &mut Vec::new());
}

/// What can run the effects' Gaussian blurs instead of the processor (the GPU the canvas draws
/// with): given a picture, one Gaussian's weights (from as many pixels before to as many after)
/// and how many times to run it over the picture (across its rows, then down its columns, the edge
/// pixels repeated), blurs the picture in place, summing as the processor sums; false when it
/// can't (the processor then does).
pub type Blurrer = dyn Fn(&mut Img, &[f32], u32) -> bool + Send + Sync;

/// Pictures with fewer pixels than this are blurred on the processor (sending them costs more
/// than it saves).
pub const LEAST_SENT: usize = 256 * 256;

static BLURRER: std::sync::RwLock<Option<std::sync::Arc<Blurrer>>> = std::sync::RwLock::new(None);

/// Sets (or, with none, takes away) what runs the effects' blurs instead of the processor.
pub fn set_blurrer(b: Option<std::sync::Arc<Blurrer>>) {
    *BLURRER.write().unwrap_or_else(std::sync::PoisonError::into_inner) = b;
}

fn blurrer() -> Option<std::sync::Arc<Blurrer>> {
    BLURRER.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

/// The weights of a Gaussian of spread `sigma` (pixels) as the effects' blur takes them: from
/// 4 σ before to 4 σ after (1 to 4096 pixels), adding up to one.
pub fn blur_weights(sigma: f32) -> Vec<f32> {
    super::blur::gaussian_weights(sigma)
}

/// The working picture and where it lies: `origin` is its top-left corner in the layer's
/// pixels, `scale` its pixels per layer pixel.
struct Work {
    img: Img,
    origin: Vec2,
    scale: f32,
}

impl Work {
    /// Shrinks the picture by `f` (below 1).
    fn shrink(&mut self, f: f32) {
        let w = ((self.img.w as f32 * f).round() as usize).max(1);
        let h = ((self.img.h as f32 * f).round() as usize).max(1);
        let actual = w as f32 / self.img.w.max(1) as f32;
        self.img = self.img.resized(w, h);
        self.scale *= actual;
    }
}

/// How far an effect grows the picture on each side (left, top, right, bottom), in working
/// pixels, at `scale` (the picture lying at `origin` in the layer's pixels).
fn growth(
    kind: &EffectKind,
    (scale, origin): (f32, Vec2),
    linear: [f32; 4],
    (w, h): (usize, usize),
) -> (usize, usize, usize, usize) {
    let past = |r: [f32; 4]| {
        let side = |v: f32| v.clamp(0.0, 1.0e6) as usize;
        (side(-r[0]), side(-r[1]), side(r[2] - w as f32), side(r[3] - h as f32))
    };
    match kind {
        EffectKind::Warp(warp) => past(warp_rect(warp, (w, h))),
        EffectKind::Perspective(p) => past(perspective_rect(p, (w, h))),
        EffectKind::Mesh(m) => mesh_rect(m, scale, origin).map_or((0, 0, 0, 0), past),
        EffectKind::GaussianBlur { radius, clip_to_bounds: false } => {
            let g = (radius * scale).floor().max(0.0) as usize;
            (g, g, g, g)
        }
        EffectKind::DropShadow { radius, offset, global, .. } => {
            let (r, o) = shadow_reach(*radius, *offset, *global, scale, linear);
            let (w, h) = (w as f32, h as f32);
            let left = (o.x - r).floor().min(0.0);
            let top = (o.y - r).floor().min(0.0);
            let right = (w + o.x + r).ceil().max(w) - w;
            let bottom = (h + o.y + r).ceil().max(h) - h;
            let side = |v: f32| v.abs().min(1.0e6) as usize;
            (side(left), side(top), side(right), side(bottom))
        }
        EffectKind::Stroke { width, align, anti_alias, .. } => {
            let p = stroke_pad(*width * scale, *align, *anti_alias, scale);
            (p, p, p, p)
        }
        // a pixel can be taken from as far as the intensity reaches, so as far out
        EffectKind::TurbulentDisplace(t) => {
            let p = (t.reach() * scale).ceil().clamp(0.0, 1.0e6) as usize;
            (p, p, p, p)
        }
        _ => (0, 0, 0, 0),
    }
}

/// `bounds` (of a layer's own pixels) grown by as much as `effects`, one after another, spread what
/// lies in it; `linear` the layer's 2 × 2 map onto the canvas (see [`apply`]).
pub(crate) fn spread(bounds: IRect, effects: &[EffectKind], linear: [f32; 4]) -> IRect {
    effects.iter().fold(bounds, |b, kind| {
        let origin = Vec2::new(b.x0 as f32, b.y0 as f32);
        let (left, top, right, bottom) = growth(kind, (1.0, origin), linear, (b.width() as usize, b.height() as usize));
        let by = |v: usize| i32::try_from(v).unwrap_or(1 << 20).min(1 << 20);
        IRect::new(b.x0 - by(left), b.y0 - by(top), b.x1 + by(right), b.y1 + by(bottom))
    })
}

/// A shadow's blur radius and offset in working pixels: in global space taken back through the
/// layer's own turn and scale (`linear`, its 2 × 2 map a, b, c, d onto the canvas).
pub(super) fn shadow_reach(radius: f32, offset: Vec2, global: bool, scale: f32, linear: [f32; 4]) -> (f32, Vec2) {
    let (mut r, mut o) = (radius * scale, offset * scale);
    if global {
        let [a, b, c, d] = linear;
        let det = a * d - b * c;
        if det != 0.0 && det.is_finite() {
            let inv = |v: Vec2| Vec2::new((d * v.x - c * v.y) / det, (-b * v.x + a * v.y) / det);
            o = inv(o);
            r = inv(Vec2::new(r / SQRT_2, r / SQRT_2)).length();
        }
    }
    (r, o)
}

/// The margin a stroke adds round the picture: anti-aliased, room too for its soft rim, which is
/// measured from the edge within the outermost pixels (see `stroke`).
fn stroke_pad(w: f32, align: StrokeAlign, anti_alias: bool, scale: f32) -> usize {
    let extra = if anti_alias { scale.max(super::stroke::RAMP + super::stroke::SLACK) } else { 0.0 };
    let p = match align {
        StrokeAlign::Inside => scale,
        StrokeAlign::Center => w / 2.0 + extra,
        StrokeAlign::Outside => w + extra,
    };
    p.floor().clamp(0.0, 1.0e6) as usize
}

/// Whether `effects` need a layer drawn from shapes worked on at the quality's full size rather
/// than at its pixels' (pixelate, halftone, perspective, mesh and warp).
pub fn needs_full_size(effects: &[EffectKind]) -> bool {
    effects.iter().any(|k| {
        matches!(
            k,
            EffectKind::Pixelate { .. }
                | EffectKind::Halftone { .. }
                | EffectKind::Perspective(_)
                | EffectKind::Mesh(_)
                | EffectKind::Warp(_)
        )
    })
}

/// The working pixels per layer pixel for shapes whose box is `bounds`: the box fitted into a
/// square `cap` a side (its longer side made `cap` long); none for an empty box.
pub fn full_size_scale(bounds: IRect, cap: u32) -> Option<f32> {
    let longest = bounds.width().max(bounds.height());
    (longest > 0 && !bounds.is_empty()).then(|| cap.max(4) as f32 / longest as f32)
}

/// Shapes (or what a group or row holds) drawn at the quality's full size: the picture their
/// effects start from, kept while only the effects change (a warp being dragged).
#[derive(Clone, Debug, PartialEq)]
pub struct FullPicture {
    w: usize,
    h: usize,
    /// Premultiplied RGBA, row by row.
    bytes: Vec<u8>,
    /// Its top left corner in the layer's pixels, and its pixels per layer pixel.
    origin: Vec2,
    scale: f32,
}

impl FullPicture {
    /// What lies in `bounds` (the layer's pixels) drawn by `draw` at the quality's full size (see
    /// [`full_size_scale`]); `draw` is given the map from the layer's pixels onto the picture and
    /// the picture's size. None for an empty box.
    pub fn draw(bounds: IRect, cap: u32, draw: impl FnOnce(Affine, u32, u32) -> Raster) -> Option<FullPicture> {
        let s = full_size_scale(bounds, cap)?;
        let side = |v: u32| (v as f32 * s).ceil().clamp(1.0, cap.max(4) as f32) as u32;
        let (w, h) = (side(bounds.width()), side(bounds.height()));
        let origin = Vec2::new(bounds.x0 as f32, bounds.y0 as f32);
        let m = Affine { a: s, b: 0.0, c: 0.0, d: s, e: -origin.x * s, f: -origin.y * s };
        let bytes = draw(m, w, h).read_rect(IRect::new(0, 0, w as i32, h as i32));
        Some(FullPicture { w: w as usize, h: h as usize, bytes, origin, scale: s })
    }

    /// Its size in pixels.
    pub fn size(&self) -> (usize, usize) {
        (self.w, self.h)
    }

    /// Its pixels per layer pixel.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// The working picture it starts.
    fn work(&self) -> Work {
        let img = Img::from_bytes(self.w, self.h, &self.bytes);
        Work { img, origin: self.origin, scale: self.scale }
    }

    /// Runs `effects` on it, the result brought back to the pixels of a layer `width` × `height`.
    pub fn apply(&self, (width, height): (u32, u32), effects: &[EffectKind], cap: u32, linear: [f32; 4]) -> Raster {
        run_all(self.work(), effects, cap, linear, (width, height))
    }
}

/// The sizes a picture worked on at the quality's full size goes through under effects that leave
/// its size alone (see [`full_work`]), for the GPU to do the processor's sums over the same pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FullWork {
    /// The picture as it is drawn: its size, and the map from the layer's pixels onto it.
    pub drawn: (u32, u32),
    pub to: Affine,
    /// The size the effects work at (the picture made that little smaller first, to leave the
    /// two pixels their chain keeps free), and its pixels per layer pixel.
    pub size: (u32, u32),
    pub scale: f32,
    /// The layer's pixels the result is brought back to: each the average of what it covers when
    /// worked on larger (see [`FullWork::averaged`]), else mixed from the pixels round it.
    pub placed: IRect,
}

impl FullWork {
    /// Whether the result is brought back by averaging (worked on larger than the layer's pixels)
    /// rather than mixed from the four working pixels round each of them.
    pub fn averaged(&self) -> bool {
        self.scale > 1.0
    }
}

/// What [`FullPicture::draw`] and then [`FullPicture::apply`] do with what lies in `bounds` of a
/// layer `canvas` big, under effects that neither grow nor move the picture (the adjustments, a
/// pixelate), as sizes: none for an empty box (or one no picture can be made of).
pub fn full_work(bounds: IRect, cap: u32, canvas: (u32, u32)) -> Option<FullWork> {
    let s = full_size_scale(bounds, cap)?;
    let cap = cap.max(4);
    let side = |v: u32| (v as f32 * s).ceil().clamp(1.0, cap as f32) as u32;
    let (w, h) = (side(bounds.width()), side(bounds.height()));
    let origin = Vec2::new(bounds.x0 as f32, bounds.y0 as f32);
    let to = Affine { a: s, b: 0.0, c: 0.0, d: s, e: -origin.x * s, f: -origin.y * s };
    // the first effect's fit, as [`run_all_keeping`] works it out (nothing grows)
    let grown = w.max(h) as usize;
    let room = cap as usize - 2;
    let fit = if grown > room { room as f32 / grown as f32 } else { 1.0 };
    let (size, scale) = if fit < 1.0 {
        let w2 = ((w as f32 * fit).round() as u32).max(1);
        let h2 = ((h as f32 * fit).round() as u32).max(1);
        ((w2, h2), s * (w2 as f32 / w.max(1) as f32))
    } else {
        ((w, h), s)
    };
    if scale.is_nan() || scale <= 0.0 {
        return None;
    }
    let x0 = origin.x.floor().max(0.0) as i32;
    let y0 = origin.y.floor().max(0.0) as i32;
    let x1 = (origin.x + size.0 as f32 / scale).ceil().min(canvas.0 as f32) as i32;
    let y1 = (origin.y + size.1 as f32 / scale).ceil().min(canvas.1 as f32) as i32;
    (x1 > x0 && y1 > y0).then_some(FullWork { drawn: (w, h), to, size, scale, placed: IRect::new(x0, y0, x1, y1) })
}

/// The sizes a picture's painted part goes through in [`apply`] when it is larger than the
/// working size allows, under effects that neither grow nor move it (the adjustments, a pixelate),
/// for the GPU to do the processor's sums over the same pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmallerWork {
    /// The box round what is painted, in the picture's pixels: the picture worked on.
    pub painted: IRect,
    /// Its size made smaller to the working size (its longer side `cap` long; as it is when no
    /// longer than that).
    pub first: (u32, u32),
    /// The size the effects work at (made that little smaller again, to leave the two pixels their
    /// chain keeps free), and its pixels per picture pixel (below 1).
    pub size: (u32, u32),
    pub scale: f32,
    /// The picture's pixels the result is mixed back to (within `limit`).
    pub placed: IRect,
}

/// What [`apply`] does with the painted box `painted` of a picture under effects that neither grow
/// nor move it, its result kept within `limit`, as sizes: none where it works on the picture as it
/// is (no larger than `cap` with the two pixels the chain keeps free), or on an empty box.
pub fn smaller_work(painted: IRect, cap: u32, limit: IRect) -> Option<SmallerWork> {
    let cap = cap.max(4) as usize;
    let (w, h) = (painted.width() as usize, painted.height() as usize);
    if painted.is_empty() || w.max(h) + 2 <= cap {
        return None;
    }
    // as [`Work::shrink`] makes it smaller: each side rounded, the scale the width's
    let shrunk = |(w, h): (usize, usize), f: f32, scale: f32| {
        let (w2, h2) = (((w as f32 * f).round() as usize).max(1), ((h as f32 * f).round() as usize).max(1));
        ((w2, h2), scale * (w2 as f32 / w.max(1) as f32))
    };
    let (mut at, mut scale) = ((w, h), 1.0f32);
    if w.max(h) > cap {
        (at, scale) = shrunk(at, cap as f32 / w.max(h) as f32, scale);
    }
    let first = at;
    let grown = at.0.max(at.1);
    if grown > cap - 2 {
        (at, scale) = shrunk(at, (cap - 2) as f32 / grown as f32, scale);
    }
    if scale.is_nan() || scale <= 0.0 || scale >= 1.0 {
        return None;
    }
    // as [`place`] brings it back
    let (ox, oy) = (painted.x0 as f32, painted.y0 as f32);
    let x0 = (painted.x0).max(limit.x0);
    let y0 = (painted.y0).max(limit.y0);
    let x1 = (ox + at.0 as f32 / scale).ceil().min(limit.x1 as f32) as i32;
    let y1 = (oy + at.1 as f32 / scale).ceil().min(limit.y1 as f32) as i32;
    let size = |(w, h): (usize, usize)| (w as u32, h as u32);
    (x1 > x0 && y1 > y0).then_some(SmallerWork {
        painted,
        first: size(first),
        size: size(at),
        scale,
        placed: IRect::new(x0, y0, x1, y1),
    })
}

/// The sizes and triangles a picture's painted part goes through in [`apply`] under a chain the
/// GPU runs that ends in a perspective or a warp (pixelates before it), when the processor makes it
/// smaller (to the working size, by the two pixels the chain keeps free, or as the bend draws it
/// within them), for the GPU to do the processor's sums over the same pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct BentWork {
    /// The box round what is painted, in the picture's pixels: the picture worked on.
    pub painted: IRect,
    /// Its size made smaller to the working size (as it is when no longer than that).
    pub first: (u32, u32),
    /// The size the pixelates and the bend work on (made that little smaller again where a
    /// pixelate leaves the two pixels free), and its pixels per picture pixel.
    pub size: (u32, u32),
    pub scale: f32,
    /// The bend's triangles: from that picture's pixels to the bent picture's (its top left
    /// corner at 0, 0).
    pub tris: Vec<super::bend::Tri>,
    /// The bent picture's size, where its top left corner lies in the picture's pixels, and its
    /// pixels per picture pixel.
    pub bent: (u32, u32),
    pub origin: Vec2,
    pub bent_scale: f32,
    /// The picture's pixels the result is mixed back to (within `limit`).
    pub placed: IRect,
}

/// What [`apply`] does with the painted box `painted` of a picture under `effects` (pixelates,
/// then a perspective or a warp), its result kept within `limit`, as sizes and triangles: none
/// where it works on the picture as it is (no smaller, the bend drawn at its own size), on an
/// empty box, or under any other chain.
pub fn bent_work(painted: IRect, effects: &[EffectKind], cap: u32, limit: IRect) -> Option<BentWork> {
    let (last, before) = effects.split_last()?;
    let bends = matches!(last, EffectKind::Perspective(_) | EffectKind::Warp(_));
    if painted.is_empty() || !bends || !before.iter().all(|k| matches!(k, EffectKind::Pixelate { .. })) {
        return None;
    }
    let cap = cap.max(4) as usize;
    let (w, h) = (painted.width() as usize, painted.height() as usize);
    // as [`Work::shrink`] makes it smaller: each side rounded, the scale the width's
    let shrunk = |(w, h): (usize, usize), f: f32, scale: f32| {
        let (w2, h2) = (((w as f32 * f).round() as usize).max(1), ((h as f32 * f).round() as usize).max(1));
        ((w2, h2), scale * (w2 as f32 / w.max(1) as f32))
    };
    let (mut at, mut scale) = ((w, h), 1.0f32);
    if w.max(h) > cap {
        (at, scale) = shrunk(at, cap as f32 / w.max(h) as f32, scale);
    }
    let first = at;
    // the first pixelate's fit (nothing grows before the bend)
    if !before.is_empty() && at.0.max(at.1) > cap - 2 {
        (at, scale) = shrunk(at, (cap - 2) as f32 / at.0.max(at.1) as f32, scale);
    }
    // the bend's fit, as [`run_all_keeping`] works it out
    let origin = Vec2::new(painted.x0 as f32, painted.y0 as f32);
    let (l, t, r, b) = growth(last, (scale, origin), [1.0, 0.0, 0.0, 1.0], at);
    let grown = (at.0 + l + r).max(at.1 + t + b);
    let fit = if grown > cap - 2 { (cap - 2) as f32 / grown as f32 } else { 1.0 };
    if at == (w, h) && fit >= 1.0 {
        return None;
    }
    let (mut tris, rect, _, fit) = bend_plan(last, at, (scale, origin), fit)?;
    let bent_scale = scale * fit;
    if bent_scale.is_nan() || bent_scale <= 0.0 {
        return None;
    }
    // as [`redrawn`] draws it and [`run_all_keeping`] moves its corner
    let [rx0, ry0, rx1, ry1] = rect;
    let bent = (((rx1 - rx0) as usize).max(1), ((ry1 - ry0) as usize).max(1));
    let corner = Vec2::new(rx0, ry0);
    for t in &mut tris {
        t.to = t.to.map(|p| p - corner);
    }
    let origin = origin - Vec2::new(-rx0, -ry0) * (1.0 / bent_scale);
    // as [`place`] brings it back
    let x0 = origin.x.floor().max(limit.x0 as f32) as i32;
    let y0 = origin.y.floor().max(limit.y0 as f32) as i32;
    let x1 = (origin.x + bent.0 as f32 / bent_scale).ceil().min(limit.x1 as f32) as i32;
    let y1 = (origin.y + bent.1 as f32 / bent_scale).ceil().min(limit.y1 as f32) as i32;
    let size = |(w, h): (usize, usize)| (w as u32, h as u32);
    (x1 > x0 && y1 > y0).then_some(BentWork {
        painted,
        first: size(first),
        size: size(at),
        scale,
        tris,
        bent: size(bent),
        origin,
        bent_scale,
        placed: IRect::new(x0, y0, x1, y1),
    })
}

/// Runs `effects` on the shapes `art` (in a layer `width` × `height`), drawn at the quality's full
/// size (see [`full_size_scale`]) rather than at the layer's pixels, the result brought back to them.
/// None when there is nothing to draw differently.
pub fn apply_art(
    art: &VectorArt,
    size: (u32, u32),
    effects: &[EffectKind],
    cap: u32,
    linear: [f32; 4],
) -> Option<Raster> {
    if effects.is_empty() {
        return None;
    }
    let full = FullPicture::draw(art.bounds(), cap, |m, w, h| art.mapped(m).render(w, h))?;
    Some(full.apply(size, effects, cap, linear))
}

/// Whether `effects` place anything by the box they work over: a perspective's corners and a warp's
/// points are kept in fractions of it (a mesh's points are places of the picture).
pub fn laid_over_box(effects: &[EffectKind]) -> bool {
    effects.iter().any(|k| matches!(k, EffectKind::Perspective(_) | EffectKind::Warp(_)))
}

/// Runs `effects` (in order; see [`super::drawn_at`]) on `layer`'s painted part. `linear` is the
/// layer's 2 × 2 map onto the canvas (for shadows in global space), `cap` the longest working
/// side. None when there is nothing to draw differently: no effects, or nothing painted.
pub fn apply(layer: &Raster, effects: &[EffectKind], cap: u32, linear: [f32; 4]) -> Option<Raster> {
    apply_over(layer, None, effects, cap, linear)
}

/// As [`apply`], a perspective or a warp among `effects` working over `over` (as far as the
/// picture reaches), what the layer shows wherever its ink lies in it, rather than over the box
/// round its ink; what lies outside it isn't drawn.
pub fn apply_over(
    layer: &Raster,
    over: Option<IRect>,
    effects: &[EffectKind],
    cap: u32,
    linear: [f32; 4],
) -> Option<Raster> {
    if effects.is_empty() {
        return None;
    }
    let over = over.filter(|_| laid_over_box(effects)).map(|b| b.intersect(layer.reach()));
    let rect = over.filter(|b| !b.is_empty()).unwrap_or_else(|| layer.content_bounds());
    if rect.is_empty() {
        return None;
    }
    let img = Img::from_raster(layer, rect);
    let work = Work { img, origin: Vec2::new(rect.x0 as f32, rect.y0 as f32), scale: 1.0 };
    let past = layer.has_beyond();
    Some(run_all_keeping(work, effects, cap, linear, (layer.width(), layer.height()), past))
}

/// Runs `effects` on the working picture within `cap` pixels a side, then puts it back on a picture
/// `size` big.
fn run_all(work: Work, effects: &[EffectKind], cap: u32, linear: [f32; 4], size: (u32, u32)) -> Raster {
    run_all_keeping(work, effects, cap, linear, size, false)
}

/// The longer side (working pixels) of the picture `kind` makes of the working picture at its size
/// now: the picture grown on each side (see [`growth`]); under a mesh the box round where its
/// points show alone, which is all it draws however far from the picture that lies (measured with
/// the picture, points carried far off made it smaller than it need be, and so blurred).
fn longest_after(kind: &EffectKind, work: &Work, linear: [f32; 4]) -> usize {
    let (w, h) = (work.img.w, work.img.h);
    if let EffectKind::Mesh(m) = kind {
        let side = |v: f32| v.clamp(0.0, 2.0e6) as usize;
        return mesh_rect(m, work.scale, work.origin).map_or(0, |r| side(r[2] - r[0]).max(side(r[3] - r[1])));
    }
    let (l, t, r, b) = growth(kind, (work.scale, work.origin), linear, (w, h));
    (w + l + r).max(h + t + b)
}

/// As [`run_all`]; with `past`, what lands past the canvas is kept as far as the picture's reach
/// (a layer holding pixels past the page: see [`Raster::reach`]). What a warp, a perspective or a
/// mesh carries past the canvas is always kept so: the layer's move may show it there.
fn run_all_keeping(
    mut work: Work,
    effects: &[EffectKind],
    cap: u32,
    linear: [f32; 4],
    (width, height): (u32, u32),
    past: bool,
) -> Raster {
    let past = past
        || effects.iter().any(|k| matches!(k, EffectKind::Warp(_) | EffectKind::Perspective(_) | EffectKind::Mesh(_)));
    let cap = cap.max(4) as usize;
    let longest = work.img.w.max(work.img.h);
    if longest > cap {
        work.shrink(cap as f32 / longest as f32);
    }
    for kind in effects {
        let started = std::time::Instant::now();
        let grown = longest_after(kind, &work, linear);
        let fit = if grown > cap - 2 { (cap - 2) as f32 / grown as f32 } else { 1.0 };
        // a warp, a perspective or a mesh draws its picture that much smaller itself (one pass);
        // the others work on the picture made smaller first
        let shift = match run_in_place(kind, &mut work, linear, fit) {
            Some((l, t)) => Vec2::new(l as f32, t as f32),
            None => bend_pass(kind, &mut work, fit),
        };
        work.origin = work.origin - shift * (1.0 / work.scale);
        super::timing::record(kind, started.elapsed());
    }
    place(work, width, height, past)
}

/// `img` (its top left at `origin` in the layer's pixels, `s` of its pixels to one of the layer's,
/// `s` above 1) brought to the layer's pixels from (`x0`, `y0`), `w` × `h` of them: each the average
/// of the part of `img` it covers (clear past its edges), across and then down.
fn averaged(img: &Img, origin: Vec2, s: f32, (x0, y0): (i32, i32), (w, h): (usize, usize)) -> Img {
    // for each output pixel along an axis, the input pixels its span covers (the end ones in part)
    // with their weights; the sum then shared by `s`
    let spans = |n: usize, start: i32, o: f32, len: usize| -> Vec<Vec<(usize, f32)>> {
        (0..n)
            .map(|p| {
                let p = p as f32 + start as f32 - o;
                let (a, b) = (p * s, (p + 1.0) * s);
                let end = b.min(len as f32);
                let mut at = a.floor().max(0.0);
                let mut span = Vec::new();
                while at < end {
                    span.push((at as usize, (b.min(at + 1.0) - a.max(at)).max(0.0)));
                    at += 1.0;
                }
                span
            })
            .collect()
    };
    let gather = |span: &[(usize, f32)], get: &dyn Fn(usize) -> [f32; 4]| {
        let mut sum = CLEAR;
        for &(at, wgt) in span {
            for (t, v) in sum.iter_mut().zip(get(at)) {
                *t += v * wgt;
            }
        }
        sum.map(|v| v / s)
    };
    let (cols, rows) = (spans(w, x0, origin.x, img.w), spans(h, y0, origin.y, img.h));
    let mut across = Img::new(w, img.h);
    let iw = img.w;
    in_bands(&mut across.px, w, &|y0, band| {
        for (dy, row) in band.chunks_mut(w.max(1)).enumerate() {
            let src = img.px.get((y0 + dy) * iw..(y0 + dy + 1) * iw).unwrap_or_default();
            for (p, span) in row.iter_mut().zip(&cols) {
                *p = gather(span, &|i| src.get(i).copied().unwrap_or(CLEAR));
            }
        }
    });
    let mut out = Img::new(w, h);
    in_bands(&mut out.px, w, &|y0, band| {
        for (dy, row) in band.chunks_mut(w.max(1)).enumerate() {
            let span = rows.get(y0 + dy).map_or(&[][..], Vec::as_slice);
            for (x, p) in row.iter_mut().enumerate() {
                *p = gather(span, &|j| across.px.get(j * w + x).copied().unwrap_or(CLEAR));
            }
        }
    });
    out
}

/// The working picture put back on a picture of the layer's size: each of the layer's pixels the
/// average of what it covers when it was worked on larger, else mixed from the pixels round it.
fn place(work: Work, width: u32, height: u32, past: bool) -> Raster {
    let out = Raster::new(width, height);
    let s = work.scale;
    let (ox, oy) = (work.origin.x, work.origin.y);
    // within the canvas, or (with `past`) as far past it as the picture reaches
    let limit = if past { out.reach() } else { out.bounds() };
    let x0 = ox.floor().max(limit.x0 as f32) as i32;
    let y0 = oy.floor().max(limit.y0 as f32) as i32;
    let x1 = (ox + work.img.w as f32 / s).ceil().min(limit.x1 as f32) as i32;
    let y1 = (oy + work.img.h as f32 / s).ceil().min(limit.y1 as f32) as i32;
    if x1 <= x0 || y1 <= y0 || s.is_nan() || s <= 0.0 {
        return out;
    }
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let mut bytes = vec![[0u8; 4]; w * h];
    let img = &work.img;
    let row_of = |y: isize| {
        (y >= 0 && (y as usize) < img.h).then(|| img.px.get(y as usize * img.w..(y as usize + 1) * img.w)).flatten()
    };
    let px = |row: Option<&[[f32; 4]]>, x: isize| {
        if x < 0 { CLEAR } else { row.and_then(|r| r.get(x as usize)).copied().unwrap_or(CLEAR) }
    };
    if s > 1.0 {
        let placed = averaged(img, work.origin, s, (x0, y0), (w, h));
        in_bands(&mut bytes, w, &|yb, band| {
            for (b, v) in band.iter_mut().zip(placed.px.get(yb * w..).unwrap_or_default()) {
                *b = to_bytes(*v);
            }
        });
    } else if s == 1.0 && ox.fract() == 0.0 && oy.fract() == 0.0 {
        // pixel for pixel
        let cols: Vec<isize> = (0..w).map(|x| ((x as i32 + x0) as f32 - ox) as isize).collect();
        in_bands(&mut bytes, w, &|yb, band| {
            for (dy, out_row) in band.chunks_mut(w).enumerate() {
                let row = row_of((((yb + dy) as i32 + y0) as f32 - oy) as isize);
                for (b, &x) in out_row.iter_mut().zip(&cols) {
                    *b = to_bytes(px(row, x));
                }
            }
        });
    } else {
        // mixed from the four working pixels round each pixel's middle, clear past the picture
        let axis = |n: usize, start: i32, o: f32| -> Vec<(isize, f32)> {
            (0..n)
                .map(|i| {
                    let f = ((i as i32 + start) as f32 + 0.5 - o) * s - 0.5;
                    let f0 = f.floor();
                    (f0 as isize, f - f0)
                })
                .collect()
        };
        let (cols, rows) = (axis(w, x0, ox), axis(h, y0, oy));
        in_bands(&mut bytes, w, &|yb, band| {
            for (dy, out_row) in band.chunks_mut(w).enumerate() {
                let Some(&(y, ty)) = rows.get(yb + dy) else { continue };
                let (upper, lower) = (row_of(y), row_of(y + 1));
                for (b, &(x, tx)) in out_row.iter_mut().zip(&cols) {
                    let (a, bb, c, d) = (px(upper, x), px(upper, x + 1), px(lower, x), px(lower, x + 1));
                    let mut v = CLEAR;
                    for (i, o) in v.iter_mut().enumerate() {
                        let p = |q: [f32; 4]| q.get(i).copied().unwrap_or(0.0);
                        let top = p(a) + (p(bb) - p(a)) * tx;
                        let bottom = p(c) + (p(d) - p(c)) * tx;
                        *o = top + (bottom - top) * ty;
                    }
                    *b = to_bytes(v);
                }
            }
        });
    }
    let mut out = raster_with(out, (x0, y0), (w, h), &bytes);
    let whole = IRect::new(x0, y0, x1, y1);
    if past && whole.intersect(out.bounds()) != whole {
        out.paste_past_canvas(x0, y0, w as u32, h as u32, bytes.as_flattened());
    }
    out
}

/// `out` (clear) with `px` (`w` × `h`, row by row) pasted on at `x0`, `y0`, as
/// [`Raster::paste`] does it (a tile only where they hold something), the tiles made in bands.
fn raster_with(mut out: Raster, (x0, y0): (i32, i32), (w, h): (usize, usize), px: &[[u8; 4]]) -> Raster {
    let (cols, rows) = out.grid();
    let target = IRect::new(x0, y0, x0 + w as i32, y0 + h as i32).intersect(out.bounds());
    let mut tiles: Vec<Option<Tile>> = vec![None; (cols * rows) as usize];
    let cols = cols as usize;
    bands_from(&mut tiles, cols, 16, &|r0, band| {
        for (k, slot) in band.iter_mut().enumerate() {
            let (tx, ty) = ((k % cols) as u32, (r0 + k / cols) as u32);
            let (ox, oy) = ((tx * TILE) as i32, (ty * TILE) as i32);
            let part = target.intersect(IRect::new(ox, oy, ox + TILE as i32, oy + TILE as i32));
            if part.is_empty() {
                continue;
            }
            let len = part.width() as usize;
            let row = |py: i32| {
                let at = ((py - y0) as usize) * w + (part.x0 - x0) as usize;
                px.get(at..at + len)
            };
            // a part of only clear pixels makes no tile
            if !(part.y0..part.y1).any(|py| row(py).is_some_and(|r| r.iter().any(|p| p[3] > 0))) {
                continue;
            }
            let mut tile = Tile::transparent();
            for py in part.y0..part.y1 {
                let at = (((py - oy) as u32 * TILE + (part.x0 - ox) as u32) * 4) as usize;
                if let (Some(src), Some(dst)) = (row(py), tile.px.get_mut(at..at + len * 4)) {
                    dst.copy_from_slice(src.as_flattened());
                }
            }
            *slot = Some(tile);
        }
    });
    for (i, tile) in tiles.into_iter().enumerate() {
        if let Some(t) = tile {
            out.set_tile((i % cols) as u32, (i / cols) as u32, Some(Arc::new(t)));
        }
    }
    out
}

/// A working pixel as bytes: alpha within 0..1, no colour above it, each over 255 and rounded.
fn to_bytes(v: [f32; 4]) -> [u8; 4] {
    let a = v[3].clamp(0.0, 1.0);
    let mut out = [0u8; 4];
    for (k, (o, c)) in out.iter_mut().zip(v).enumerate() {
        // premultiplied: no colour above its alpha
        let c = if k < 3 { c.clamp(0.0, a) } else { a };
        *o = round_byte(c * 255.0);
    }
    out
}

/// The rectangle (working pixels, whole) a warp's picture covers over a working picture of `w` ×
/// `h`: round its points.
fn warp_rect(warp: &crate::distort::Warp, (w, h): (usize, usize)) -> [f32; 4] {
    let r = super::warp::reach(warp, [0.0, 0.0, w as f32, h as f32]);
    [r[0].floor(), r[1].floor(), r[2].ceil(), r[3].ceil()]
}

/// The rectangle (working pixels, whole) a perspective's picture covers over a working picture of
/// `w` x `h`: round its corners.
fn perspective_rect(p: &crate::distort::Perspective, (w, h): (usize, usize)) -> [f32; 4] {
    let r = super::perspective::reach(p, [0.0, 0.0, w as f32, h as f32]);
    [r[0].floor(), r[1].floor(), r[2].ceil(), r[3].ceil()]
}

/// The rectangle (working pixels, whole) a mesh's picture covers, its points shown in the layer's
/// pixels and the working picture lying at `origin` at `scale`: round where its points show; none
/// when it draws nothing.
fn mesh_rect(m: &super::mesh::Mesh, scale: f32, origin: Vec2) -> Option<[f32; 4]> {
    if !m.draws() {
        return None;
    }
    let mut r = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    for p in m.shown_points().iter().map(|p| (*p - origin) * scale).filter(|p| p.is_finite()) {
        r = [r[0].min(p.x), r[1].min(p.y), r[2].max(p.x), r[3].max(p.y)];
    }
    let r = r.map(|v| v.clamp(-1.0e6, 1.0e6));
    (r[2] > r[0] && r[3] > r[1]).then(|| [r[0].floor(), r[1].floor(), r[2].ceil(), r[3].ceil()])
}

/// The working picture drawn through `tris` onto a new one covering `rect` (working pixels; past
/// its edges its edge pixels with `clamp`, else clear); how far its corner moved up and left.
fn redrawn(work: &mut Work, tris: &[super::bend::Tri], rect: [f32; 4], clamp: bool) -> Vec2 {
    let [x0, y0, x1, y1] = rect;
    let (w, h) = (((x1 - x0) as usize).max(1), ((y1 - y0) as usize).max(1));
    work.img = super::bend::draw(&work.img, tris, (w, h), Vec2::new(x0, y0), clamp);
    Vec2::new(-x0, -y0)
}

/// A warp, a perspective or a mesh carrying the working picture (the warp's and the perspective's
/// box: the whole of it; the mesh's points in the layer's pixels), drawn `fit` times as large (below
/// 1 when it would pass the quality's size); how far its corner moved.
fn bend_pass(kind: &EffectKind, work: &mut Work, fit: f32) -> Vec2 {
    let Some((tris, rect, clamp, fit)) = bend_plan(kind, (work.img.w, work.img.h), (work.scale, work.origin), fit)
    else {
        return Vec2::ZERO;
    };
    let shift = redrawn(work, &tris, rect, clamp);
    work.scale *= fit;
    shift
}

/// What [`bend_pass`] draws a working picture `w` × `h` (at `scale`, lying at `origin`) through:
/// its triangles, the rectangle (working pixels, whole) it draws onto, whether its edge pixels
/// repeat past it, and the fit it is drawn at; none where it draws nothing.
fn bend_plan(
    kind: &EffectKind,
    (iw, ih): (usize, usize),
    (scale, origin): (f32, Vec2),
    fit: f32,
) -> Option<(Vec<super::bend::Tri>, [f32; 4], bool, f32)> {
    let (w, h) = (iw as f32, ih as f32);
    let mut tris = match kind {
        EffectKind::Warp(warp) => super::bend::warp_tris(warp, [0.0, 0.0, w, h]),
        EffectKind::Perspective(p) => super::bend::perspective_tris(p, [0.0, 0.0, w, h]),
        EffectKind::Mesh(m) => {
            if !m.draws() {
                return None;
            }
            let to_work = |p: Vec2| (p - origin) * scale;
            let shown = m.shown_points();
            m.triangles()
                .filter_map(|t| {
                    let rest = t.map(|i| m.points.get(i).copied().map(to_work));
                    let now = t.map(|i| shown.get(i).copied().map(to_work));
                    Some(super::bend::Tri {
                        ids: t.map(|i| i as u32),
                        from: [rest[0]?, rest[1]?, rest[2]?],
                        to: [now[0]?, now[1]?, now[2]?],
                        depth: 0.0,
                    })
                })
                .collect()
        }
        _ => return None,
    };
    let fit = if fit.is_finite() && fit > 0.0 { fit.min(1.0) } else { 1.0 };
    for t in &mut tris {
        t.to = t.to.map(|p| p * fit);
    }
    let rect = match kind {
        EffectKind::Mesh(m) => mesh_rect(m, scale * fit, origin),
        EffectKind::Warp(warp) => Some(warp_rect(warp, (iw, ih)).map(|v| v * fit)),
        EffectKind::Perspective(p) => Some(perspective_rect(p, (iw, ih)).map(|v| v * fit)),
        _ => None,
    }?;
    let rect = [rect[0].floor(), rect[1].floor(), rect[2].ceil(), rect[3].ceil()];
    // the warp and the perspective repeat their edge pixels past their box; the mesh doesn't
    let clamp = !matches!(kind, EffectKind::Mesh(_));
    Some((tris, rect, clamp, fit))
}

/// Runs one effect that works on the picture where it is (made `fit` times as large first); how far
/// it grew on the left and top (none for a warp, a perspective or a mesh, which move it).
fn run_in_place(kind: &EffectKind, work: &mut Work, linear: [f32; 4], fit: f32) -> Option<(usize, usize)> {
    if matches!(kind, EffectKind::Warp(_) | EffectKind::Mesh(_) | EffectKind::Perspective(_)) {
        return None;
    }
    if fit < 1.0 {
        work.shrink(fit);
    }
    let s = work.scale;
    let size = (work.img.w, work.img.h);
    Some(match kind {
        EffectKind::GaussianBlur { radius, clip_to_bounds } => {
            let r = radius * s;
            if !*clip_to_bounds {
                let g = r.floor().max(0.0) as usize;
                work.img = work.img.padded((g, g, g, g));
                effect_blur(&mut work.img, r);
                return Some((g, g));
            }
            effect_blur(&mut work.img, r);
            (0, 0)
        }
        EffectKind::DropShadow { radius, colour, opacity, offset, global } => {
            let grow = growth(kind, (s, work.origin), linear, size);
            let (r, o) = shadow_reach(*radius, *offset, *global, s, linear);
            work.img = drop_shadow(&work.img, grow, r, o, [colour.r, colour.g, colour.b], *opacity);
            (grow.0, grow.1)
        }
        EffectKind::Pixelate { cell_size, pivot } => {
            pixelate(&mut work.img, *cell_size as f32 * s, *pivot);
            (0, 0)
        }
        EffectKind::ChromaKey { colour, threshold, feathering } => {
            chroma_key(&mut work.img, [colour.r, colour.g, colour.b], *threshold, *feathering);
            (0, 0)
        }
        EffectKind::Adjustments { hue, saturation, brightness, contrast } => {
            adjust(&mut work.img, *hue, *saturation, *brightness, *contrast);
            (0, 0)
        }
        EffectKind::Sharpness { amount } => {
            sharpen(&mut work.img, *amount);
            (0, 0)
        }
        EffectKind::Halftone { size: cell, rotation, bleed } => {
            halftone(&mut work.img, cell * s, *rotation, *bleed);
            (0, 0)
        }
        EffectKind::Stroke { width, align, colour, anti_alias } => {
            let p = stroke_pad(width * s, *align, *anti_alias, s);
            work.img = work.img.padded((p, p, p, p));
            super::stroke::stroke(&mut work.img, width * s, *align, *colour, *anti_alias);
            (p, p)
        }
        EffectKind::TurbulentDisplace(t) => {
            let p = (t.reach() * s).ceil().clamp(0.0, 1.0e6) as usize;
            work.img = work.img.padded((p, p, p, p));
            let origin = work.origin - Vec2::new(p as f32, p as f32) * (1.0 / s.max(1e-6));
            work.img = displaced(&work.img, t, origin, s);
            (p, p)
        }
        _ => (0, 0),
    })
}

/// `img` (its top left at `origin` in the layer's pixels, `s` of its pixels to one of the
/// layer's) with each pixel taken from where `t`'s field sends it: the four pixels round that
/// place mixed (anti-aliased), else the nearest; clear past the picture.
pub(super) fn displaced(img: &Img, t: &super::turbulence::Turbulence, origin: Vec2, s: f32) -> Img {
    let (w, h) = (img.w, img.h);
    let mut out = Img::new(w, h);
    let at = |x: isize, y: isize| -> [f32; 4] {
        if x < 0 || y < 0 || x as usize >= w || y as usize >= h {
            return CLEAR;
        }
        img.px.get(y as usize * w + x as usize).copied().unwrap_or(CLEAR)
    };
    let s = s.max(1e-6);
    in_bands(&mut out.px, w, &|y0, band| {
        for (dy, row) in band.chunks_mut(w.max(1)).enumerate() {
            let y = y0 + dy;
            for (x, p) in row.iter_mut().enumerate() {
                // the pixel's middle in the layer's pixels, moved by the field there
                let layer = origin + Vec2::new(x as f32 + 0.5, y as f32 + 0.5) * (1.0 / s);
                let d = t.displacement(layer) * s;
                let (fx, fy) = (x as f32 + d.x, y as f32 + d.y);
                *p = if t.anti_alias {
                    let (x0, y0) = (fx.floor(), fy.floor());
                    let (tx, ty) = (fx - x0, fy - y0);
                    let (xi, yi) = (x0 as isize, y0 as isize);
                    let mix = |p: [f32; 4], q: [f32; 4], t: f32| {
                        let mut o = p;
                        for (o, q) in o.iter_mut().zip(q) {
                            *o += (q - *o) * t;
                        }
                        o
                    };
                    let top = mix(at(xi, yi), at(xi + 1, yi), tx);
                    let bottom = mix(at(xi, yi + 1), at(xi + 1, yi + 1), tx);
                    mix(top, bottom, ty)
                } else {
                    at(fx.round() as isize, fy.round() as isize)
                };
            }
        }
    });
    out
}

/// The layer's silhouette in `rgb` at `opacity`, moved by `o` and blurred by `r`, with the layer
/// over it; on a picture grown by `grow`.
pub(super) fn drop_shadow(
    img: &Img,
    grow: (usize, usize, usize, usize),
    r: f32,
    o: Vec2,
    rgb: [f32; 3],
    opacity: f32,
) -> Img {
    let (l, t, rr, b) = grow;
    let w = img.w + l + rr;
    let mut out = Img::new(w, img.h + t + b);
    let (lf, tf) = (l as f32, t as f32);
    // the silhouette: the layer's alpha mixed from the four pixels round each shadow pixel's
    // middle moved back by the offset (clear past the layer), each column's and row's place once
    let place = |n: usize, back: f32, off: f32| -> Vec<(isize, f32)> {
        (0..n)
            .map(|i| {
                let f = i as f32 + 0.5 - back - off - 0.5;
                let f0 = f.floor();
                (f0 as isize, f - f0)
            })
            .collect()
    };
    let (cols, rows) = (place(w, lf, o.x), place(out.h, tf, o.y));
    let alpha = |y: isize, x: isize| {
        if x < 0 || y < 0 || x as usize >= img.w || y as usize >= img.h {
            return 0.0;
        }
        img.px.get(y as usize * img.w + x as usize).map_or(0.0, |p| p[3])
    };
    let silhouette = |y: isize, ty: f32, x: isize, tx: f32| {
        let (a, b, c, d) = (alpha(y, x), alpha(y, x + 1), alpha(y + 1, x), alpha(y + 1, x + 1));
        let top = a + (b - a) * tx;
        let bottom = c + (d - c) * tx;
        (top + (bottom - top) * ty) * opacity
    };
    let sigma = SIGMA_PER_RADIUS * r;
    if rgb.iter().all(|c| *c == 0.0 || *c == 1.0) && super::shrunk::shrink_for(sigma) == 1 {
        // a black shadow (or one of full and no strength in each colour): its colours are its
        // strength or nothing, so its strength alone is blurred, the same sums as for all four and a
        // quarter of them (less work than sending it to the GPU and back too)
        let mut strength = vec![[0.0f32; 1]; w * out.h];
        in_bands(&mut strength, w, &|y0, band| {
            for (dy, row) in band.chunks_mut(w.max(1)).enumerate() {
                let Some(&(y, ty)) = rows.get(y0 + dy) else { continue };
                for (p, &(x, tx)) in row.iter_mut().zip(&cols) {
                    *p = [silhouette(y, ty, x, tx)];
                }
            }
        });
        super::blur::gaussian_blur_plane(&mut strength, (w, out.h), sigma, 2);
        in_bands(&mut out.px, w, &|y0, band| {
            for (p, [a]) in band.iter_mut().zip(strength.get(y0 * w..).unwrap_or_default()) {
                *p = [rgb[0] * a, rgb[1] * a, rgb[2] * a, *a];
            }
        });
    } else {
        in_bands(&mut out.px, w, &|y0, band| {
            for (dy, row) in band.chunks_mut(w.max(1)).enumerate() {
                let Some(&(y, ty)) = rows.get(y0 + dy) else { continue };
                for (p, &(x, tx)) in row.iter_mut().zip(&cols) {
                    let a = silhouette(y, ty, x, tx);
                    *p = [rgb[0] * a, rgb[1] * a, rgb[2] * a, a];
                }
            }
        });
        effect_blur(&mut out, r);
    }
    // the layer itself over its shadow
    let iw = img.w;
    in_bands(&mut out.px, w, &|y0, band| {
        for (dy, row) in band.chunks_mut(w.max(1)).enumerate() {
            let Some(y) = (y0 + dy).checked_sub(t).filter(|y| *y < img.h) else { continue };
            let (Some(src), Some(dst)) = (img.px.get(y * iw..(y + 1) * iw), row.get_mut(l..l + iw)) else { continue };
            for (d, p) in dst.iter_mut().zip(src) {
                let keep = 1.0 - p[3];
                for (d, s) in d.iter_mut().zip(p) {
                    *d = s + *d * keep;
                }
            }
        }
    });
    out
}

/// The pixel each of `n` pixels along an axis shows under a pixelate of cells `cell` long (above
/// 0), the grid moved back by `pivot`'s share of what the cells overhang the axis by: its cell's
/// first pixel (the nearest edge one past the picture).
fn pixelate_shown(n: usize, cell: f32, pivot: f32) -> Vec<usize> {
    let g = (cell - n as f32 % cell) * pivot;
    (0..n)
        .map(|i| {
            let c = ((i as f32 + 0.5 + g) / cell).floor() * cell;
            (c.floor() as isize).clamp(0, n as isize - 1) as usize
        })
        .collect()
}

/// The pixel each column and each row of a working picture `w` × `h` shows under a pixelate of
/// cells `cell` working pixels a side anchored by `pivot` (see [`pixelate`]); none where it changes
/// nothing.
pub fn pixelate_maps((w, h): (usize, usize), cell: f32, pivot: Vec2) -> Option<(Vec<usize>, Vec<usize>)> {
    super::positive(cell).then(|| (pixelate_shown(w, cell, pivot.x), pixelate_shown(h, cell, pivot.y)))
}

/// Cells of `cell` pixels, each showing one pixel of the picture, the grid anchored by `pivot`.
pub(super) fn pixelate(img: &mut Img, cell: f32, pivot: Vec2) {
    if !super::positive(cell) {
        return;
    }
    let (cols, rows) = (pixelate_shown(img.w, cell, pivot.x), pixelate_shown(img.h, cell, pivot.y));
    let src = std::mem::replace(img, Img::new(img.w, img.h));
    let iw = src.w;
    in_bands(&mut img.px, iw, &|y0, band| {
        for (dy, row) in band.chunks_mut(iw.max(1)).enumerate() {
            let Some(&y) = rows.get(y0 + dy) else { continue };
            let from = src.px.get(y * iw..(y + 1) * iw).unwrap_or_default();
            for (p, &x) in row.iter_mut().zip(&cols) {
                *p = from.get(x).copied().unwrap_or(CLEAR);
            }
        }
    });
}

/// The blue- and red-difference parts (Cb, Cr, without their offset) of a colour.
fn chroma([r, g, b]: [f32; 3]) -> (f32, f32) {
    (-0.168_736 * r - 0.331_264 * g + 0.5 * b, 0.5 * r - 0.418_688 * g - 0.081_312 * b)
}

/// Takes out what lies near `key` in Cb/Cr, its alpha and the key colour itself.
pub(super) fn chroma_key(img: &mut Img, key: [f32; 3], threshold: f32, feathering: f32) {
    let upper = threshold.max(0.0);
    let lower = (upper * (1.0 - feathering)).clamp(0.0, upper);
    let (kb, kr) = chroma(key);
    let top = upper.max(lower).min(1.0);
    map_pixels(img, &|p| {
        let (cb, cr) = chroma([p[0], p[1], p[2]]);
        let d = ((kb - cb).powi(2) + (kr - cr).powi(2)).sqrt();
        let m = if d <= lower {
            0.0
        } else if d < top && top > lower {
            (d - lower) / (top - lower)
        } else {
            1.0
        };
        let k = 1.0 - m;
        [(p[0] - k * key[0]).max(0.0), (p[1] - k * key[1]).max(0.0), (p[2] - k * key[2]).max(0.0), (p[3] - k).max(0.0)]
    });
}

/// Hue turned, then saturation, brightness and contrast changed, on the unpremultiplied colour.
pub(super) fn adjust(img: &mut Img, hue: f32, saturation: f32, brightness: f32, contrast: f32) {
    map_pixels(img, &|p| {
        let (mut c, a) = straight(p);
        if hue != 0.0 {
            let [h, s, v] = to_hsb(c);
            let h = rem_one(h + hue);
            c = from_hsb([h, s, v]);
        }
        let l = 0.2125 * c[0] + 0.7154 * c[1] + 0.0721 * c[2];
        for v in &mut c {
            *v = l + (*v - l) * (1.0 + saturation);
            *v = (*v + brightness).clamp(0.0, 1.0);
            if contrast != 0.0 {
                *v = (*v - 0.5) * (1.0 + contrast) + 0.5;
            }
        }
        [c[0] * a, c[1] * a, c[2] * a, a]
    });
}

/// Hue (0..1), saturation and brightness of a colour, by the usual branch-free conversion.
pub(super) fn to_hsb([r, g, b]: [f32; 3]) -> [f32; 3] {
    let e = 1.0e-10;
    let p = if g < b { [b, g, -1.0, 2.0 / 3.0] } else { [g, b, 0.0, -1.0 / 3.0] };
    let q = if r < p[0] { [p[0], p[1], p[3], r] } else { [r, p[1], p[2], p[0]] };
    let d = q[0] - q[3].min(q[1]);
    [(q[2] + (q[3] - q[1]) / (6.0 * d + e)).abs(), d / (q[0] + e), q[0]]
}

pub(super) fn from_hsb([h, s, v]: [f32; 3]) -> [f32; 3] {
    let part = |k: f32| {
        let x = (rem_six(6.0 * h + k) - 3.0).abs() - 1.0;
        v * (1.0 + (x.clamp(0.0, 1.0) - 1.0) * s)
    };
    [part(0.0), part(4.0), part(2.0)]
}

/// Each pixel pushed away from the average of its four neighbours, alpha too.
pub(super) fn sharpen(img: &mut Img, amount: f32) {
    let src = std::mem::replace(img, Img::new(img.w, img.h));
    let k = 5.0 * amount;
    let (w, h) = (src.w, src.h);
    let row_of = |y: usize| src.px.get(y * w..(y + 1) * w).unwrap_or_default();
    in_bands(&mut img.px, w, &|y0, band| {
        for (dy, out) in band.chunks_mut(w.max(1)).enumerate() {
            let y = y0 + dy;
            // this row and the ones over and under it (the edge repeated)
            let (up, here, down) = (row_of(y.saturating_sub(1)), row_of(y), row_of((y + 1).min(h - 1)));
            let at = |row: &[[f32; 4]], x: usize| row.get(x).copied().unwrap_or(CLEAR);
            for (x, o) in out.iter_mut().enumerate() {
                let mut avg = CLEAR;
                let (left, right) = (x.saturating_sub(1), (x + 1).min(w - 1));
                for v in [at(here, left), at(here, right), at(up, x), at(down, x)] {
                    for (s, v) in avg.iter_mut().zip(v) {
                        *s += v / 4.0;
                    }
                }
                let (ac, aa) = straight(avg);
                let (cc, ca) = straight(at(here, x));
                let a = (ca + k * (ca - aa)).clamp(0.0, 1.0);
                let c = |i: usize| {
                    let (c, n) = (cc.get(i).copied().unwrap_or(0.0), ac.get(i).copied().unwrap_or(0.0));
                    (c + k * (c - n)).clamp(0.0, 1.0) * a
                };
                *o = [c(0), c(1), c(2), a];
            }
        }
    });
}

/// Black dots in a turned grid of `cell` pixels, as large as each cell's colour is dark and
/// opaque; the picture's own colours are dropped.
pub(super) fn halftone(img: &mut Img, cell: f32, rotation: f32, bleed: f32) {
    if !super::positive(cell) {
        return;
    }
    let src = img.clone();
    let (sin, cos) = rotation.sin_cos();
    // into the grid's space and back
    let turn = |p: Vec2| Vec2::new(cos * p.x - sin * p.y, sin * p.x + cos * p.y);
    let back = |p: Vec2| Vec2::new(cos * p.x + sin * p.y, -sin * p.x + cos * p.y);
    let grow = 1.0 + bleed * (SQRT_2 - 1.0);
    let dot = |corner: Vec2, q: Vec2| {
        let m = corner + Vec2::new(cell / 2.0, cell / 2.0);
        let at = back(m);
        let (c, a) = straight(src.clamped(floor(at.x) as isize, floor(at.y) as isize));
        let l = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
        let r = a * 0.5 * (1.0 - l) * cell * grow;
        let d = q.distance(m);
        if d <= r + 1.0 {
            let t = (d + 0.5 - r).clamp(0.0, 1.0);
            1.0 - t * t * (3.0 - 2.0 * t)
        } else {
            0.0
        }
    };
    fill_rows(&mut img.px, src.w, &|x, y| {
        let q = turn(Vec2::new(x as f32 + 0.5, y as f32 + 0.5));
        let corner = Vec2::new(floor(q.x / cell) * cell, floor(q.y / cell) * cell);
        let d = q - (corner + Vec2::new(cell / 2.0, cell / 2.0));
        let next = if d.x.abs() > d.y.abs() {
            corner + Vec2::new(cell.copysign(d.x), 0.0)
        } else {
            corner + Vec2::new(0.0, cell.copysign(d.y))
        };
        let cov = dot(corner, q).max(dot(next, q));
        [0.0, 0.0, 0.0, cov]
    });
}

#[cfg(test)]
pub(super) fn img_of(w: usize, h: usize, f: impl Fn(usize, usize) -> [f32; 4]) -> Img {
    let mut img = Img::new(w, h);
    for y in 0..h {
        for x in 0..w {
            img.px[y * w + x] = f(x, y);
        }
    }
    img
}

/// The working picture `img` (its corner at `origin` in the layer's pixels, `scale` of its pixels
/// to one of the layer's) put back on a picture `width` × `height`, for the tests.
#[cfg(test)]
pub(super) fn place_img(img: Img, origin: Vec2, scale: f32, width: u32, height: u32) -> Raster {
    place(Work { img, origin, scale }, width, height, false)
}

/// The sizes [`run_all_keeping`] works at on a painted box `w` × `h` under effects that neither
/// grow nor move it (made smaller to `cap` where larger, then as the first effect makes it smaller
/// to leave the chain's two pixels free), and its scale, for the tests.
#[cfg(test)]
pub(super) fn kept_sizes(w: usize, h: usize, cap: u32) -> ((usize, usize), (usize, usize), f32) {
    let cap = cap.max(4) as usize;
    let mut work = Work { img: Img::new(w, h), origin: Vec2::ZERO, scale: 1.0 };
    if w.max(h) > cap {
        work.shrink(cap as f32 / w.max(h) as f32);
    }
    let first = (work.img.w, work.img.h);
    let longest = first.0.max(first.1);
    if longest > cap - 2 {
        work.shrink((cap - 2) as f32 / longest as f32);
    }
    (first, (work.img.w, work.img.h), work.scale)
}

#[cfg(test)]
pub(super) mod passes {
    //! The single passes, for the tests.
    pub(in crate::effects) use super::{
        adjust, chroma_key, drop_shadow, from_hsb, halftone, pixelate, shadow_reach, sharpen, to_hsb,
    };
}
