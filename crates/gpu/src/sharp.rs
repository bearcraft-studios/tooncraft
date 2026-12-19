//! Vector layers drawn sharp past 100 %. A vector layer's picture is drawn at the canvas's pixels,
//! so zoomed in it shows them as a pixel layer does. Past 100 % its shapes are drawn again at the
//! view's scale over the part of the canvas in sight (and a margin round it), and the frame is
//! composited in that scaled plane, a screen's size, in place of at the canvas's pixels (while the
//! pictures don't hold what shows, after a zoom out faster than they are drawn, there all the same,
//! their layers showing their own pictures blended rather than blocky). At 100 %
//! or less a vector layer placed scaled or turned has its shapes drawn again through its placing
//! at the canvas's own pixels (its picture would be squeezed or stretched there, and a layer
//! scaled down shows jagged), and the frame is composited as usual. Nothing changes while no
//! vector layer has such a picture.

use std::any::Any;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{OnceLock, mpsc};

use tooncraft_engine::geom::{Affine, Vec2};
use tooncraft_engine::layered::Layered;
use tooncraft_engine::raster::Raster;
use tooncraft_engine::transform::mapped_bounds;
use tooncraft_engine::vector::VectorArt;

use crate::{Area, Frame, FrameLayer, FrameSelection, NEAREST_ABOVE, UNMOVED, ViewMap};

/// The view's scale (screen pixels to a canvas pixel) past which vector layers are drawn sharp.
pub const SHARP_ABOVE: f32 = 1.001;

/// How far sharp pictures reach past the part in sight, each side, as a share of its size: a pan
/// within it keeps them.
pub const SHARP_MARGIN: f32 = 0.25;

/// The most pixels a side of a sharp picture.
pub const SHARP_MOST_SIDE: u32 = 8192;

/// The most tiles of new sharp pictures a frame sends to their textures (6 MB): the last ones
/// show until they are all sent.
pub const SHARP_SEND_TILES: usize = 384;

/// The most textures of sharp pictures no longer shown a frame lets go of (each a fraction of a
/// millisecond).
pub(crate) const SHARP_LET_GO_TEXTURES: usize = 4;

/// Textures of sharp pictures no longer shown are kept for the next ones (see
/// `Renderer::sharp_spare`) while they take at most this part (one in so many) of the budget for
/// pictures not shown.
pub(crate) const SHARP_SPARE_PART: u64 = 2;

/// `t` dropped away from the frames, on a thread of its own: a screen's worth of pictures' tiles
/// takes milliseconds to let go of. (Here, should the thread not start.)
pub fn let_go<T: Send + 'static>(t: T) {
    static AWAY: OnceLock<Option<mpsc::Sender<Box<dyn Any + Send>>>> = OnceLock::new();
    let away = AWAY.get_or_init(|| {
        let (send, take) = mpsc::channel::<Box<dyn Any + Send>>();
        let thread = std::thread::Builder::new().name("let go".into()).spawn(move || take.iter().for_each(drop));
        thread.ok().map(|_| send)
    });
    if let Some(away) = away {
        let _ = away.send(Box::new(t));
    }
}

/// One vector layer's shapes drawn in a plane: the picture, its corner in the plane's pixels, and
/// the stamp of the layer's own picture and its map to the canvas it was drawn for (a layer
/// changed or moved since shows its own picture until it is drawn again); the part of the canvas
/// `[x0, y0, x1, y1]` the picture holds, and the one the shapes reach there.
#[derive(Clone, Debug)]
pub struct SharpLayer {
    pub pixels: Raster,
    pub at: (i32, i32),
    pub stamp: u64,
    pub transform: [f32; 6],
    pub holds: [f32; 4],
    pub reach: [f32; 4],
}

impl SharpLayer {
    /// Whether it holds all of its layer that shows where the part `sight` of the canvas is in
    /// sight: a picture that doesn't would show its layer cut, its layer's own picture whole.
    fn serves(&self, sight: [f32; 4]) -> bool {
        let ([a, b, c, d], [x0, y0, x1, y1]) = (self.reach, sight);
        let part = [a.max(x0), b.max(y0), c.min(x1), d.min(y1)];
        part[0] >= part[2] || part[1] >= part[3] || holds(self.holds, part)
    }
}

/// Vector layers' sharp pictures: the plane they were drawn in (canvas pixels to it, a scale and a
/// move), the part of the canvas they hold `[x0, y0, x1, y1]`, and each by its layer's id.
#[derive(Clone, Debug)]
pub struct Sharp {
    pub plane: [f32; 6],
    pub holds: [f32; 4],
    pub layers: HashMap<u64, SharpLayer>,
    generation: u64,
}

static GENERATION: AtomicU64 = AtomicU64::new(1);

impl Sharp {
    pub fn new(plane: [f32; 6], holds: [f32; 4], layers: HashMap<u64, SharpLayer>) -> Sharp {
        Sharp { plane, holds, layers, generation: GENERATION.fetch_add(1, Ordering::Relaxed) }
    }

    /// The one usable for `layer` where the part `sight` of the canvas is in sight: drawn for its
    /// picture as it is, where it is (or, while its picture is still being unpacked and a clear
    /// one stands in, the one it showed: see [`Raster::is_placeholder`]), holding all that shows
    /// of it.
    fn for_layer(&self, layer: &FrameLayer<'_>, sight: [f32; 4]) -> Option<&SharpLayer> {
        self.layers.get(&layer.id).filter(|s| {
            layer.nested.is_none()
                && (s.stamp == layer.pixels.stamp() || layer.pixels.is_placeholder())
                && s.transform == layer.transform
                && s.serves(sight)
        })
    }

    /// Whether `layer` is one of the vector layers these are for, its picture as drawn or not.
    fn vector(&self, layer: &FrameLayer<'_>) -> bool {
        layer.nested.is_none() && self.layers.contains_key(&layer.id)
    }
}

fn affine(m: [f32; 6]) -> Affine {
    let [a, b, c, d, e, f] = m;
    Affine { a, b, c, d, e, f }
}

/// `first`, then `next`.
fn then(first: [f32; 6], next: [f32; 6]) -> [f32; 6] {
    let m = affine(first).then(affine(next));
    [m.a, m.b, m.c, m.d, m.e, m.f]
}

fn upright(view: ViewMap) -> bool {
    let [a, b, c, d, ..] = view;
    b == 0.0 && c == 0.0 && a > 0.0 && (a - d).abs() <= a * 1e-6
}

/// The plane for `view` past [`SHARP_ABOVE`]: the canvas scaled as the view scales it, moved by the
/// view's fraction of a pixel when it isn't turned (so that the plane's pixels are the screen's).
pub fn plane_for(view: ViewMap) -> Option<[f32; 6]> {
    if !view.iter().all(|v| v.is_finite()) {
        return None;
    }
    let [a, b, c, d, e, f] = view;
    let k = (a * d - b * c).abs().sqrt();
    if k.is_nan() || k <= SHARP_ABOVE {
        return None;
    }
    let (x, y) = if upright(view) { (e - e.floor(), f - f.floor()) } else { (0.0, 0.0) };
    Some([k, 0.0, 0.0, k, x, y])
}

/// Whether `view` shows the canvas at 100 % or less: vector layers placed scaled or turned are
/// drawn in the canvas's own plane ([`UNMOVED`]) then.
pub fn at_most_100(view: ViewMap) -> bool {
    let [a, b, c, d, ..] = view;
    view.iter().all(|v| v.is_finite()) && (a * d - b * c).abs().sqrt() <= SHARP_ABOVE
}

/// Whether a layer placed by `transform` shows its picture scaled or turned, not only moved.
pub fn resized(transform: [f32; 6]) -> bool {
    let [a, b, c, d, ..] = transform;
    let off = |v: f32, to: f32| (v - to).abs() > 1e-5;
    transform.iter().all(|v| v.is_finite()) && (off(a, 1.0) || off(b, 0.0) || off(c, 0.0) || off(d, 1.0))
}

/// What pictures drawn in the canvas's own plane hold for a page `canvas` pixels: as far as a
/// composite round the page reaches, a page past each edge, within [`SHARP_MOST_SIDE`] a side (a
/// layer reaching farther: see [`canvas_holds_of`]).
pub fn canvas_holds(canvas: (u32, u32)) -> [f32; 4] {
    let past = |side: f32| ((SHARP_MOST_SIDE as f32 - side) / 2.0).clamp(0.0, side).floor();
    let (w, h) = (canvas.0.max(1) as f32, canvas.1.max(1) as f32);
    [-past(w), -past(h), w + past(w), h + past(h)]
}

/// The part of the canvas `[x0, y0, x1, y1]` the shapes of `art`, placed by `transform`, may reach.
fn shapes_reach(art: &VectorArt, transform: [f32; 6]) -> [f32; 4] {
    let r = mapped_bounds(affine(transform), art.bounds());
    [r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32]
}

/// What the picture of the shapes of `art`, placed by `transform`, is to hold when it is drawn in
/// the canvas's own plane for a page `canvas` pixels: [`canvas_holds`], or where the shapes reach
/// past that (a layer laid out farther than a page from the page) all they reach while that takes
/// no more than it: the picture then shows wherever the view looks. Shapes reaching over more are
/// held within it alone; where more of them shows, their layer's own picture does.
pub fn canvas_holds_of(art: &VectorArt, transform: [f32; 6], canvas: (u32, u32)) -> [f32; 4] {
    let (round, reach) = (canvas_holds(canvas), shapes_reach(art, transform));
    let size = |r: [f32; 4]| (r[2] - r[0], r[3] - r[1]);
    let ((w, h), (most_w, most_h)) = (size(reach), size(round));
    let side = SHARP_MOST_SIDE as f32;
    let small = w > 0.0 && h > 0.0 && w <= side && h <= side && w * h <= most_w * most_h;
    if small && !holds(round, reach) { reach } else { round }
}

/// The part of the canvas `[x0, y0, x1, y1]` a target `target` pixels shows through `view`.
pub fn in_sight(view: ViewMap, target: (u32, u32)) -> Option<[f32; 4]> {
    let back = affine(view).inverse()?;
    let (w, h) = (target.0 as f32, target.1 as f32);
    let corners = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| back.apply(Vec2::new(x, y)));
    let mut r = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    for p in corners {
        r = [r[0].min(p.x), r[1].min(p.y), r[2].max(p.x), r[3].max(p.y)];
    }
    r.iter().all(|v| v.is_finite()).then_some(r)
}

/// What sharp pictures made for `view` hold: the part in sight and [`SHARP_MARGIN`] round it.
pub fn holds_for(view: ViewMap, target: (u32, u32)) -> Option<[f32; 4]> {
    let [x0, y0, x1, y1] = in_sight(view, target)?;
    let (mx, my) = ((x1 - x0) * SHARP_MARGIN, (y1 - y0) * SHARP_MARGIN);
    Some([x0 - mx, y0 - my, x1 + mx, y1 + my])
}

/// Whether `outer` holds all of `inner`.
pub fn holds(outer: [f32; 4], inner: [f32; 4]) -> bool {
    outer[0] <= inner[0] && outer[1] <= inner[1] && outer[2] >= inner[2] && outer[3] >= inner[3]
}

/// The shapes of a vector layer whose own picture has `stamp` and goes on the canvas through
/// `transform`, drawn in `plane` over the part `holds` of the canvas (at most
/// [`SHARP_MOST_SIDE`] pixels a side).
pub fn draw_sharp(art: &VectorArt, transform: [f32; 6], stamp: u64, plane: [f32; 6], holds: [f32; 4]) -> SharpLayer {
    let p = affine(plane);
    let (a, b) = (p.apply(Vec2::new(holds[0], holds[1])), p.apply(Vec2::new(holds[2], holds[3])));
    let (x0, y0) = (a.x.min(b.x).floor(), a.y.min(b.y).floor());
    let side = |len: f32| (len.ceil().max(1.0) as u32).min(SHARP_MOST_SIDE);
    let (w, h) = (side(a.x.max(b.x) - x0), side(a.y.max(b.y) - y0));
    let m = then(then(transform, plane), [1.0, 0.0, 0.0, 1.0, -x0, -y0]);
    let pixels = art.mapped(affine(m)).render(w, h);
    SharpLayer { pixels, at: (x0 as i32, y0 as i32), stamp, transform, holds, reach: shapes_reach(art, transform) }
}

/// The plane to composite `frame` in for `view` in a target `target` pixels with `sharp`'s
/// pictures, the part of it in sight, and whether the pictures show: none when the view isn't past
/// 100 %, or the pictures hold what it shows but none is for a layer of the frame as it is. At the
/// pictures' scale (a pan) their own plane, so they stay pixel for pixel. Pictures that don't hold
/// what the view shows (a zoom out faster than they are drawn) don't show, but while the frame has
/// any of their layers it is composited in the view's plane all the same, so that those layers
/// show their own pictures blended there rather than as the canvas's pixels (see [`in_plane`]).
/// Pictures drawn in the canvas's own plane are shown at 100 % or less, the frame composited where
/// it usually is (no part given).
pub(crate) fn engage(
    sharp: &Sharp,
    frame: &Frame<'_>,
    view: ViewMap,
    target: (u32, u32),
) -> Option<([f32; 6], Option<Area>, bool)> {
    let leaves = frame.leaves();
    let sight = in_sight(view, target)?;
    if sharp.plane == UNMOVED {
        let any = at_most_100(view) && leaves.iter().any(|l| sharp.for_layer(l, sight).is_some());
        return any.then_some((UNMOVED, None, true));
    }
    let now = plane_for(view)?;
    let held = holds(sharp.holds, sight);
    let pictures = held && leaves.iter().any(|l| sharp.for_layer(l, sight).is_some());
    if !pictures && (held || !leaves.iter().any(|l| sharp.vector(l))) {
        return None;
    }
    let same = pictures && upright(view) && (now[0] - sharp.plane[0]).abs() <= sharp.plane[0] * 1e-5;
    let plane = if same { sharp.plane } else { now };
    // the plane's part in sight: the target carried back through the view as the plane sees it
    let sight = in_sight(then(invert(plane)?, view), target)?;
    let (x0, y0) = (sight[0].floor(), sight[1].floor());
    let (w, h) = ((sight[2].ceil() - x0).max(1.0), (sight[3].ceil() - y0).max(1.0));
    let area = Area { x: x0 as i32, y: y0 as i32, width: w as u32, height: h as u32 };
    Some((plane, Some(area), pictures))
}

fn invert(m: [f32; 6]) -> Option<[f32; 6]> {
    let i = affine(m).inverse()?;
    Some([i.a, i.b, i.c, i.d, i.e, i.f])
}

/// The view from the plane `plane` to the target.
pub(crate) fn view_in(view: ViewMap, plane: [f32; 6]) -> ViewMap {
    invert(plane).map_or(view, |back| then(back, view))
}

/// The bit set in every sharp picture's texture id (see [`texture_id`]), in no layer's id.
const TEXTURE_ID_BIT: u64 = 1 << 63;

/// The id of `s`'s texture, `layer`'s sharp picture: one for each picture, so that the next one
/// is sent while this one shows.
pub(crate) fn texture_id(layer: u64, s: &SharpLayer) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (layer, s.pixels.stamp(), s.at, s.pixels.width(), s.pixels.height()).hash(&mut h);
    h.finish() | TEXTURE_ID_BIT
}

/// Whether `id` is a sharp picture's texture's (see [`texture_id`]): a picture that never changes.
pub(crate) fn is_texture_id(id: u64) -> bool {
    id & TEXTURE_ID_BIT != 0
}

/// Whether a picture placed by `transform` is scaled up past [`NEAREST_ABOVE`].
fn past_nearest(transform: [f32; 6]) -> bool {
    let [a, b, c, d, ..] = transform;
    (a * d - b * c).abs().sqrt() > NEAREST_ABOVE
}

/// `frame` in `plane`, each picture saying itself whether it takes the nearest pixel (see
/// `Corners::said_nearest`): every map carried into it; with `pictures`, each vector layer with a
/// sharp picture showing that; pictures shown pixel for pixel (in a plane scaled past the canvas)
/// or scaled up past [`NEAREST_ABOVE`] taking the nearest pixel (as the screen shows the canvas's
/// when zoomed in). Without `pictures` (they don't hold what shows) the vector layers they are for
/// show their own pictures blended however far they are scaled up: soft for a moment, not blocky.
/// Of the pictures, only those holding what shows of their layers in `sight`, the part of the
/// canvas in sight, show.
pub(crate) fn in_plane<'c>(
    frame: &Frame<'c>,
    sharp: &'c Sharp,
    plane: [f32; 6],
    pictures: bool,
    sight: Option<[f32; 4]>,
) -> Frame<'c> {
    let usable = |l: &FrameLayer<'c>| sight.filter(|_| pictures).and_then(|sight| sharp.for_layer(l, sight));
    let back = invert(sharp.plane).unwrap_or(UNMOVED);
    let layers: Vec<_> = frame
        .layers
        .iter()
        .map(|item| {
            item.map(&mut |l: &FrameLayer<'c>| match usable(l) {
                Some(s) => {
                    let at = [1.0, 0.0, 0.0, 1.0, s.at.0 as f32, s.at.1 as f32];
                    let transform = if plane == sharp.plane { at } else { then(then(at, back), plane) };
                    FrameLayer {
                        id: texture_id(l.id, s),
                        pixels: &s.pixels,
                        transform,
                        nearest: past_nearest(transform),
                        nested: None,
                        ..*l
                    }
                }
                None if !pictures && sharp.vector(l) => FrameLayer { transform: then(l.transform, plane), ..*l },
                None => {
                    let transform = then(l.transform, plane);
                    let shown_as_pixels = plane != UNMOVED && l.transform == UNMOVED;
                    FrameLayer { transform, nearest: l.nearest || shown_as_pixels || past_nearest(transform), ..*l }
                }
            })
        })
        .collect();
    let selection = frame.selection.map(|s| FrameSelection { transform: then(s.transform, plane), ..s });
    let k = plane[0];
    let scaled = |v: u32| ((v as f32 * k).ceil() as u32).max(1);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (frame.revision, sharp.generation, plane.map(f32::to_bits), pictures).hash(&mut h);
    // (which of the pictures show: the same frame in another sight may show others)
    layers.iter().flat_map(Layered::leaves).for_each(|l| l.id.hash(&mut h));
    Frame {
        canvas: (scaled(frame.canvas.0), scaled(frame.canvas.1)),
        paper: frame.paper,
        paper_infinite: frame.paper_infinite,
        layers,
        selection,
        revision: h.finish(),
    }
}

/// The map scaling the canvas by `k` about its corner.
pub(crate) fn scaling(k: f32) -> [f32; 6] {
    [k, 0.0, 0.0, k, 0.0, 0.0]
}

/// `frame` carried into the plane scaling the canvas by `k`, under 1 (see `wide_area`): every map
/// carried into it, each picture saying itself whether it takes the nearest pixel (see
/// `Corners::said_nearest`), as those still scaled up past [`NEAREST_ABOVE`] there do.
pub(crate) fn scaled_down<'c>(frame: &Frame<'c>, k: f32) -> Frame<'c> {
    let plane = scaling(k);
    let carried = |l: &FrameLayer<'c>| {
        let transform = then(l.transform, plane);
        FrameLayer { transform, nearest: l.nearest || past_nearest(transform), ..*l }
    };
    let layers = frame.layers.iter().map(|item| item.map(&mut |l: &FrameLayer<'c>| carried(l))).collect();
    let scaled = |v: u32| ((v as f32 * k).ceil() as u32).max(1);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (frame.revision, k.to_bits(), "scaled down").hash(&mut h);
    Frame {
        canvas: (scaled(frame.canvas.0), scaled(frame.canvas.1)),
        paper: frame.paper,
        paper_infinite: frame.paper_infinite,
        layers,
        selection: frame.selection.map(|s| FrameSelection { transform: then(s.transform, plane), ..s }),
        revision: h.finish(),
    }
}
