//! Glyphs in colours of their own (emoji): layers of outlines filled with flat colours and
//! gradients, clipped, transformed and composited as the font's colour tables say (`COLR`/`CPAL`,
//! both versions), or pictures (`CBDT`, `sbix`). They are drawn in their own colours, not the
//! text's (a layer the font leaves to the text's colour takes it), at the opacity of the text's
//! colour, smoothed as other glyphs are: outlines by their coverage, pictures by sampling between
//! their pixels (halved first while they are drawn at under half their size).

use ttf_parser::colr::{ClipBox, CompositeMode, GradientExtend, Paint, Painter};
use ttf_parser::{Face, GlyphId, OutlineBuilder, RasterImageFormat, RgbaColor, Transform};

use crate::colour::Rgba;
use crate::geom::{Affine, IRect, Vec2};
use crate::raster::{Raster, TILE, tiles_over};
use crate::vector::scan::{Coverage, FillRule, coverage};

/// How a glyph is drawn in colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColourKind {
    /// Layers of outlines (`COLR`).
    Layers,
    /// A picture (`CBDT`, `sbix`).
    Picture,
}

/// How glyph `id` of `face` is drawn in colour, if it is.
pub fn colour_kind(face: &Face, id: GlyphId) -> Option<ColourKind> {
    let t = face.tables();
    if t.colr.is_some() && face.is_color_glyph(id) {
        return Some(ColourKind::Layers);
    }
    if (t.cbdt.is_some() || t.sbix.is_some()) && face.glyph_raster_image(id, u16::MAX).is_some() {
        return Some(ColourKind::Picture);
    }
    None
}

/// The most pixels one colour glyph is drawn over (a larger one is left out).
const MOST_PIXELS: usize = 1 << 22;

/// Draws colour glyph `id` of `face` into `target`: `place` maps its font units (y up) onto the
/// target's pixels, `ppem` is how many pixels its em is there; `fill` (the text's colour) gives the
/// opacity and the colour of the layers left to the text. Drawn within `clip` (past the target's
/// canvas too, as far as it reaches). Whether it was a colour glyph.
pub fn draw(
    target: &mut Raster,
    face: &Face,
    id: GlyphId,
    (place, ppem): (Affine, f32),
    fill: Rgba,
    clip: IRect,
) -> bool {
    match colour_kind(face, id) {
        Some(ColourKind::Layers) => {
            draw_layers(target, face, id, place, fill, clip);
            true
        }
        Some(ColourKind::Picture) => {
            draw_picture(target, face, id, (place, ppem), fill.clamped().a, clip);
            true
        }
        None => false,
    }
}

/// A premultiplied colour, 0..1.
type Px = [f32; 4];

fn premultiplied(c: RgbaColor, alpha: f32) -> Px {
    let a = f32::from(c.alpha) / 255.0 * alpha;
    [f32::from(c.red) / 255.0 * a, f32::from(c.green) / 255.0 * a, f32::from(c.blue) / 255.0 * a, a]
}

/// `a × ka + b × kb`, channel by channel.
fn mix(a: Px, ka: f32, b: Px, kb: f32) -> Px {
    let mut out = [0.0; 4];
    for ((o, x), y) in out.iter_mut().zip(a).zip(b) {
        *o = x * ka + y * kb;
    }
    out
}

/// From `a` to `b` by `k`.
fn lerp(a: Px, b: Px, k: f32) -> Px {
    mix(a, 1.0 - k, b, k)
}

fn affine(t: Transform) -> Affine {
    Affine { a: t.a, b: t.b, c: t.c, d: t.d, e: t.e, f: t.f }
}

/// Lays premultiplied pixels over `target` within `rect` (past its canvas too, as far as it
/// reaches) at `opacity`: `at(x, y)` gives each.
fn lay_over(target: &mut Raster, rect: IRect, opacity: f32, mut at: impl FnMut(i32, i32) -> Px) {
    let rect = rect.intersect(target.reach());
    if rect.is_empty() || opacity <= 0.0 {
        return;
    }
    if rect.intersect(target.bounds()) != rect {
        target.mark_past_edge();
    }
    for (tx, ty) in tiles_over(rect) {
        let (ox, oy) = (tx * TILE as i32, ty * TILE as i32);
        let area = rect.intersect(IRect::new(ox, oy, ox + TILE as i32, oy + TILE as i32));
        if area.is_empty() {
            continue;
        }
        let Some(tile) = target.tile_mut_at(tx, ty) else { continue };
        for y in area.y0..area.y1 {
            for x in area.x0..area.x1 {
                let s = at(x, y).map(|v| v * opacity);
                if s[3] <= 0.0 {
                    continue;
                }
                let i = (((y - oy) as u32 * TILE + (x - ox) as u32) * 4) as usize;
                let Some(px) = tile.px.get_mut(i..i + 4) else { continue };
                let keep = 1.0 - s[3].min(1.0);
                for (o, v) in px.iter_mut().zip(s) {
                    let out = v + f32::from(*o) / 255.0 * keep;
                    *o = (out * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

/// Collects a glyph's outline as closed polygons in pixels: font units mapped by `map`, curves cut
/// into short lines.
struct Polygons {
    map: Affine,
    out: Vec<Vec<Vec2>>,
    run: Vec<Vec2>,
    at: Vec2,
}

/// How far a curve's lines may stray from it, pixels.
const TOLERANCE: f32 = 0.1;

impl Polygons {
    fn new(map: Affine) -> Polygons {
        Polygons { map, out: Vec::new(), run: Vec::new(), at: Vec2::new(0.0, 0.0) }
    }

    fn end_run(&mut self) {
        let run = std::mem::take(&mut self.run);
        if run.len() >= 3 {
            self.out.push(run);
        }
    }

    /// Lines along a curve of `n` steps through `point(t)`.
    fn steps(&mut self, bend: f32, point: impl Fn(f32) -> Vec2) {
        let n = ((bend / TOLERANCE).sqrt() * 0.5).ceil().clamp(1.0, 64.0) as usize;
        for k in 1..=n {
            self.run.push(point(k as f32 / n as f32));
        }
    }
}

impl OutlineBuilder for Polygons {
    fn move_to(&mut self, x: f32, y: f32) {
        self.end_run();
        self.at = self.map.apply(Vec2::new(x, y));
        self.run.push(self.at);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.at = self.map.apply(Vec2::new(x, y));
        self.run.push(self.at);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (p0, p1, p2) = (self.at, self.map.apply(Vec2::new(x1, y1)), self.map.apply(Vec2::new(x, y)));
        let bend = (p0 - p1 * 2.0 + p2).length();
        self.steps(bend, |t| {
            let u = 1.0 - t;
            p0 * (u * u) + p1 * (2.0 * u * t) + p2 * (t * t)
        });
        self.at = p2;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let p0 = self.at;
        let (p1, p2, p3) =
            (self.map.apply(Vec2::new(x1, y1)), self.map.apply(Vec2::new(x2, y2)), self.map.apply(Vec2::new(x, y)));
        let bend = (p0 - p1 * 2.0 + p2).length().max((p1 - p2 * 2.0 + p3).length()) * 1.5;
        self.steps(bend, |t| {
            let u = 1.0 - t;
            p0 * (u * u * u) + p1 * (3.0 * u * u * t) + p2 * (3.0 * u * t * t) + p3 * (t * t * t)
        });
        self.at = p3;
    }

    fn close(&mut self) {
        self.end_run();
    }
}

/// The corners of a box in font units, mapped.
fn corners(map: Affine, (x0, y0, x1, y1): (f32, f32, f32, f32)) -> Vec<Vec2> {
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].iter().map(|&(x, y)| map.apply(Vec2::new(x, y))).collect()
}

/// First pass over a colour glyph's paints: the pixels its outlines can reach.
struct Reach<'f, 'a> {
    face: &'f Face<'a>,
    maps: Vec<Affine>,
    bounds: IRect,
}

impl<'a> Painter<'a> for Reach<'_, 'a> {
    fn outline_glyph(&mut self, glyph_id: GlyphId) {
        let map = self.maps.last().copied().unwrap_or(Affine::IDENTITY);
        if let Some(b) = self.face.glyph_bounding_box(glyph_id) {
            let box_ = (f32::from(b.x_min), f32::from(b.y_min), f32::from(b.x_max), f32::from(b.y_max));
            let r = crate::vector::scan::bounds(&[corners(map, box_)]);
            self.bounds = if self.bounds.is_empty() { r } else { self.bounds.union(r) };
        }
    }
    fn paint(&mut self, _: Paint<'a>) {}
    fn push_clip(&mut self) {}
    fn push_clip_box(&mut self, _: ClipBox) {}
    fn pop_clip(&mut self) {}
    fn push_layer(&mut self, _: CompositeMode) {}
    fn pop_layer(&mut self) {}
    fn push_transform(&mut self, t: Transform) {
        let top = self.maps.last().copied().unwrap_or(Affine::IDENTITY);
        self.maps.push(affine(t).then(top));
    }
    fn pop_transform(&mut self) {
        self.maps.pop();
    }
}

/// A buffer of premultiplied pixels over the glyph's area, and how it goes onto the one below.
struct Layer {
    px: Vec<Px>,
    mode: CompositeMode,
}

/// Second pass: the paints drawn into layers over the glyph's area (`area`, target pixels).
struct Canvas<'f, 'a> {
    face: &'f Face<'a>,
    area: IRect,
    maps: Vec<Affine>,
    /// The outline last given, in pixels (none yet: the whole area).
    outline: Option<Vec<Vec<Vec2>>>,
    clips: Vec<Coverage>,
    /// How many clips there were when the last one pushed was that outline's (its paints fill
    /// that clip, not the outline cut by it again).
    outline_clip: Option<usize>,
    layers: Vec<Layer>,
}

impl Canvas<'_, '_> {
    fn map(&self) -> Affine {
        self.maps.last().copied().unwrap_or(Affine::IDENTITY)
    }

    fn width(&self) -> usize {
        self.area.width() as usize
    }

    /// `cov` cut by the clip on top (none: the area).
    fn clipped(&self, cov: Coverage) -> Coverage {
        let Some(clip) = self.clips.last() else { return cov };
        let rect = cov.rect.intersect(clip.rect);
        let mut values = Vec::with_capacity((rect.width() * rect.height()) as usize);
        for y in rect.y0..rect.y1 {
            for x in rect.x0..rect.x1 {
                values.push(cov.at(x, y) * clip.at(x, y));
            }
        }
        Coverage { rect, values }
    }

    fn full(&self) -> Coverage {
        Coverage { rect: self.area, values: vec![1.0; self.width() * self.area.height() as usize] }
    }

    /// The stored outline's coverage within the clip.
    fn region(&self) -> Coverage {
        let cov = match &self.outline {
            Some(o) => coverage(o, FillRule::NonZero, self.area),
            None => self.full(),
        };
        self.clipped(cov)
    }
}

/// The colour along a gradient's line at `t`: its stops (offset, premultiplied colour) in order,
/// extended past them as `extend` says.
fn along(stops: &[(f32, Px)], t: f32, extend: GradientExtend) -> Px {
    let (Some(first), Some(last)) = (stops.first(), stops.last()) else { return [0.0; 4] };
    let span = last.0 - first.0;
    let t = if span <= 1e-6 || !t.is_finite() {
        t
    } else {
        let u = (t - first.0) / span;
        let u = match extend {
            GradientExtend::Pad => u.clamp(0.0, 1.0),
            GradientExtend::Repeat => u - u.floor(),
            GradientExtend::Reflect => {
                let m = u.rem_euclid(2.0);
                if m > 1.0 { 2.0 - m } else { m }
            }
        };
        first.0 + u * span
    };
    if t <= first.0 || !t.is_finite() {
        return first.1;
    }
    for w in stops.windows(2) {
        let (Some(a), Some(b)) = (w.first(), w.get(1)) else { continue };
        if t <= b.0 {
            let k = if b.0 - a.0 > 1e-6 { (t - a.0) / (b.0 - a.0) } else { 1.0 };
            return lerp(a.1, b.1, k);
        }
    }
    last.1
}

/// Where along a two-circle gradient point `p` falls: the largest `t` whose circle passes through
/// it with a radius not below zero; none outside the cone.
fn radial_t(p: Vec2, (c0, r0): (Vec2, f32), (c1, r1): (Vec2, f32)) -> Option<f32> {
    let cd = c1 - c0;
    let pd = p - c0;
    let dr = r1 - r0;
    let a = cd.dot(cd) - dr * dr;
    let b = pd.dot(cd) + r0 * dr;
    let c = pd.dot(pd) - r0 * r0;
    if a.abs() < 1e-6 {
        if b.abs() < 1e-9 {
            return None;
        }
        let t = c / (2.0 * b);
        return (r0 + t * dr >= 0.0).then_some(t);
    }
    let disc = b * b - a * c;
    if disc < 0.0 {
        return None;
    }
    let root = disc.sqrt();
    let (t1, t2) = ((b + root) / a, (b - root) / a);
    let (hi, lo) = if t1 > t2 { (t1, t2) } else { (t2, t1) };
    if r0 + hi * dr >= 0.0 {
        Some(hi)
    } else if r0 + lo * dr >= 0.0 {
        Some(lo)
    } else {
        None
    }
}

/// One channel of a separable blend mode, unpremultiplied.
fn blend_channel(mode: CompositeMode, s: f32, d: f32) -> f32 {
    use CompositeMode as M;
    let hard = |s: f32, d: f32| if s <= 0.5 { d * 2.0 * s } else { 1.0 - (1.0 - d) * (1.0 - (2.0 * s - 1.0)) };
    match mode {
        M::Multiply => s * d,
        M::Screen => s + d - s * d,
        M::Overlay => hard(d, s),
        M::Darken => s.min(d),
        M::Lighten => s.max(d),
        M::ColorDodge => {
            if d <= 0.0 {
                0.0
            } else if s >= 1.0 {
                1.0
            } else {
                (d / (1.0 - s)).min(1.0)
            }
        }
        M::ColorBurn => {
            if d >= 1.0 {
                1.0
            } else if s <= 0.0 {
                0.0
            } else {
                1.0 - ((1.0 - d) / s).min(1.0)
            }
        }
        M::HardLight => hard(s, d),
        M::SoftLight => {
            if s <= 0.5 {
                d - (1.0 - 2.0 * s) * d * (1.0 - d)
            } else {
                let g = if d <= 0.25 { ((16.0 * d - 12.0) * d + 4.0) * d } else { d.sqrt() };
                d + (2.0 * s - 1.0) * (g - d)
            }
        }
        M::Difference => (s - d).abs(),
        M::Exclusion => s + d - 2.0 * s * d,
        _ => s,
    }
}

fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

fn clip_colour(c: [f32; 3]) -> [f32; 3] {
    let l = lum(c);
    let (n, x) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    let mut c = c;
    if n < 0.0 && l - n > 1e-6 {
        c = c.map(|v| l + (v - l) * l / (l - n));
    }
    if x > 1.0 && x - l > 1e-6 {
        c = c.map(|v| l + (v - l) * (1.0 - l) / (x - l));
    }
    c
}

fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(c);
    clip_colour(c.map(|v| v + d))
}

fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let (n, x) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    if x - n <= 1e-6 {
        return [0.0; 3];
    }
    c.map(|v| (v - n) * s / (x - n))
}

/// The colour of a non-separable blend mode, unpremultiplied.
fn blend_whole(mode: CompositeMode, s: [f32; 3], d: [f32; 3]) -> [f32; 3] {
    use CompositeMode as M;
    match mode {
        M::Hue => set_lum(set_sat(s, sat(d)), lum(d)),
        M::Saturation => set_lum(set_sat(d, sat(s)), lum(d)),
        M::Color => set_lum(s, lum(d)),
        M::Luminosity => set_lum(d, lum(s)),
        _ => s,
    }
}

/// `s` composited onto `d` (both premultiplied) by `mode`.
fn composite(mode: CompositeMode, s: Px, d: Px) -> Px {
    use CompositeMode as M;
    let (sa, da) = (s[3], d[3]);
    let pd = |fs: f32, fd: f32| mix(s, fs, d, fd);
    match mode {
        M::Clear => [0.0; 4],
        M::Source => s,
        M::Destination => d,
        M::SourceOver => pd(1.0, 1.0 - sa),
        M::DestinationOver => pd(1.0 - da, 1.0),
        M::SourceIn => pd(da, 0.0),
        M::DestinationIn => pd(0.0, sa),
        M::SourceOut => pd(1.0 - da, 0.0),
        M::DestinationOut => pd(0.0, 1.0 - sa),
        M::SourceAtop => pd(da, 1.0 - sa),
        M::DestinationAtop => pd(1.0 - da, sa),
        M::Xor => pd(1.0 - da, 1.0 - sa),
        M::Plus => mix(s, 1.0, d, 1.0).map(|v| v.min(1.0)),
        _ => {
            let un = |p: Px| if p[3] > 1e-6 { [p[0] / p[3], p[1] / p[3], p[2] / p[3]] } else { [0.0; 3] };
            let (cs, cd) = (un(s), un(d));
            let b = match mode {
                M::Hue | M::Saturation | M::Color | M::Luminosity => blend_whole(mode, cs, cd),
                _ => [
                    blend_channel(mode, cs[0], cd[0]),
                    blend_channel(mode, cs[1], cd[1]),
                    blend_channel(mode, cs[2], cd[2]),
                ],
            };
            // the parts outside the other, and the blend where both are
            let c = mix(s, 1.0 - da, d, 1.0 - sa);
            [c[0] + sa * da * b[0], c[1] + sa * da * b[1], c[2] + sa * da * b[2], sa + da - sa * da]
        }
    }
}

impl<'a> Painter<'a> for Canvas<'_, 'a> {
    fn outline_glyph(&mut self, glyph_id: GlyphId) {
        let mut p = Polygons::new(self.map());
        self.outline = if self.face.outline_glyph(glyph_id, &mut p).is_some() {
            p.end_run();
            Some(p.out)
        } else {
            Some(Vec::new())
        };
        self.outline_clip = None;
    }

    fn paint(&mut self, paint: Paint<'a>) {
        let fresh;
        let region: &Coverage = match (self.outline_clip, self.clips.last()) {
            (Some(n), Some(clip)) if n == self.clips.len() => clip,
            _ => {
                fresh = self.region();
                &fresh
            }
        };
        if region.rect.is_empty() {
            return;
        }
        let back = self.map().inverse();
        // no variation is chosen: the default instance
        let coords: &'static [ttf_parser::NormalizedCoordinate] = &[];
        let stops = |iter: &mut dyn Iterator<Item = ttf_parser::colr::ColorStop>| -> Vec<(f32, Px)> {
            let mut s: Vec<(f32, Px)> = iter.map(|c| (c.stop_offset, premultiplied(c.color, 1.0))).collect();
            s.sort_by(|a, b| a.0.total_cmp(&b.0));
            s
        };
        // the paint's colour at a pixel's middle (font units through the inverse map)
        let colour: Box<dyn Fn(Vec2) -> Px> = match paint {
            Paint::Solid(c) => {
                let c = premultiplied(c, 1.0);
                Box::new(move |_| c)
            }
            Paint::LinearGradient(g) => {
                let s = stops(&mut g.stops(0, coords));
                let (p0, p1, p2) = (Vec2::new(g.x0, g.y0), Vec2::new(g.x1, g.y1), Vec2::new(g.x2, g.y2));
                // the line's end moved so the colour stays the same along p0 → p2
                let v02 = p2 - p0;
                let perp = Vec2::new(v02.y, -v02.x);
                let v01 = p1 - p0;
                let d = if perp.dot(perp) > 1e-9 { perp * (v01.dot(perp) / perp.dot(perp)) } else { v01 };
                let dd = d.dot(d);
                let extend = g.extend;
                Box::new(move |p| if dd > 1e-9 { along(&s, (p - p0).dot(d) / dd, extend) } else { [0.0; 4] })
            }
            Paint::RadialGradient(g) => {
                let s = stops(&mut g.stops(0, coords));
                let (c0, c1) = ((Vec2::new(g.x0, g.y0), g.r0), (Vec2::new(g.x1, g.y1), g.r1));
                let extend = g.extend;
                Box::new(move |p| radial_t(p, c0, c1).map_or([0.0; 4], |t| along(&s, t, extend)))
            }
            Paint::SweepGradient(g) => {
                let s = stops(&mut g.stops(0, coords));
                let centre = Vec2::new(g.center_x, g.center_y);
                // the angles in half turns, counter-clockwise from the right
                let (from, to) = (g.start_angle * 180.0, g.end_angle * 180.0);
                let extend = g.extend;
                Box::new(move |p| {
                    let v = p - centre;
                    let deg = v.y.atan2(v.x).to_degrees().rem_euclid(360.0);
                    if (to - from).abs() < 1e-6 {
                        return [0.0; 4];
                    }
                    along(&s, (deg - from) / (to - from), extend)
                })
            }
        };
        let (area, w) = (self.area, self.width());
        let Some(layer) = self.layers.last_mut() else { return };
        for y in region.rect.y0..region.rect.y1 {
            for x in region.rect.x0..region.rect.x1 {
                let k = region.at(x, y);
                if k <= 0.0 {
                    continue;
                }
                let at = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let c = match back {
                    Some(b) => colour(b.apply(at)),
                    None => [0.0; 4],
                };
                let i = (y - area.y0) as usize * w + (x - area.x0) as usize;
                if let Some(d) = layer.px.get_mut(i) {
                    *d = mix(c, k, *d, 1.0 - c[3] * k);
                }
            }
        }
    }

    fn push_clip(&mut self) {
        let region = self.region();
        self.clips.push(region);
        self.outline_clip = Some(self.clips.len());
    }

    fn push_clip_box(&mut self, b: ClipBox) {
        let poly = corners(self.map(), (b.x_min, b.y_min, b.x_max, b.y_max));
        let cov = self.clipped(coverage(&[poly], FillRule::NonZero, self.area));
        self.clips.push(cov);
    }

    fn pop_clip(&mut self) {
        if self.outline_clip == Some(self.clips.len()) {
            self.outline_clip = None;
        }
        self.clips.pop();
    }

    fn push_layer(&mut self, mode: CompositeMode) {
        let n = self.width() * self.area.height() as usize;
        self.layers.push(Layer { px: vec![[0.0; 4]; n], mode });
    }

    fn pop_layer(&mut self) {
        if self.layers.len() < 2 {
            return;
        }
        let Some(top) = self.layers.pop() else { return };
        let Some(under) = self.layers.last_mut() else { return };
        for (d, s) in under.px.iter_mut().zip(top.px) {
            *d = composite(top.mode, s, *d);
        }
    }

    fn push_transform(&mut self, t: Transform) {
        let top = self.map();
        self.maps.push(affine(t).then(top));
    }

    fn pop_transform(&mut self) {
        if self.maps.len() > 1 {
            self.maps.pop();
        }
    }
}

fn foreground(fill: Rgba) -> RgbaColor {
    let c = fill.clamped();
    let byte = |v: f32| (v * 255.0).round() as u8;
    RgbaColor::new(byte(c.r), byte(c.g), byte(c.b), byte(c.a))
}

/// Draws a glyph of colour layers within `clip`.
fn draw_layers(target: &mut Raster, face: &Face, id: GlyphId, place: Affine, fill: Rgba, clip: IRect) {
    // the text's colour stands in for the layers left to it; the glyph is drawn at its opacity
    let fg = foreground(Rgba { a: 1.0, ..fill });
    let mut reach = Reach { face, maps: vec![place], bounds: IRect::EMPTY };
    if face.paint_color_glyph(id, 0, fg, &mut reach).is_none() {
        return;
    }
    let area = reach.bounds.intersect(clip);
    let n = (area.width() as usize).saturating_mul(area.height() as usize);
    if area.is_empty() || n > MOST_PIXELS {
        return;
    }
    let mut canvas = Canvas {
        face,
        area,
        maps: vec![place],
        outline: None,
        clips: Vec::new(),
        outline_clip: None,
        layers: vec![Layer { px: vec![[0.0; 4]; n], mode: CompositeMode::SourceOver }],
    };
    if face.paint_color_glyph(id, 0, fg, &mut canvas).is_none() {
        return;
    }
    let Some(base) = canvas.layers.into_iter().next() else { return };
    let w = area.width() as usize;
    lay_over(target, area, fill.clamped().a, |x, y| {
        let i = (y - area.y0) as usize * w + (x - area.x0) as usize;
        base.px.get(i).copied().unwrap_or([0.0; 4])
    });
}

/// A picture's pixels, premultiplied, row by row from its top.
struct Picture {
    width: usize,
    height: usize,
    px: Vec<Px>,
}

impl Picture {
    fn at(&self, x: isize, y: isize) -> Px {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return [0.0; 4];
        }
        self.px.get(y as usize * self.width + x as usize).copied().unwrap_or([0.0; 4])
    }

    /// Between its pixels at `(u, v)` (pixel middles at whole numbers and a half).
    fn sample(&self, u: f32, v: f32) -> Px {
        let (u, v) = (u - 0.5, v - 0.5);
        let (x0, y0) = (u.floor(), v.floor());
        let (fx, fy) = (u - x0, v - y0);
        let (x0, y0) = (x0 as isize, y0 as isize);
        let (a, b, c, d) = (self.at(x0, y0), self.at(x0 + 1, y0), self.at(x0, y0 + 1), self.at(x0 + 1, y0 + 1));
        lerp(lerp(a, b, fx), lerp(c, d, fx), fy)
    }

    /// Half its size, each pixel the mean of four.
    fn halved(&self) -> Picture {
        let (w, h) = (self.width.div_ceil(2), self.height.div_ceil(2));
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let (x2, y2) = ((2 * x) as isize, (2 * y) as isize);
                let top = mix(self.at(x2, y2), 0.25, self.at(x2 + 1, y2), 0.25);
                let bottom = mix(self.at(x2, y2 + 1), 0.25, self.at(x2 + 1, y2 + 1), 0.25);
                px.push(mix(top, 1.0, bottom, 1.0));
            }
        }
        Picture { width: w, height: h, px }
    }
}

/// A glyph picture's pixels: PNG, or premultiplied BGRA; none for other forms.
fn decode(format: RasterImageFormat, data: &[u8], (width, height): (u16, u16)) -> Option<Picture> {
    match format {
        RasterImageFormat::PNG => {
            let (w, h, rgba) = crate::projfile::png::decode(data)?;
            let px = rgba
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| {
                    let a = f32::from(p[3]) / 255.0;
                    [f32::from(p[0]) / 255.0 * a, f32::from(p[1]) / 255.0 * a, f32::from(p[2]) / 255.0 * a, a]
                })
                .collect();
            Some(Picture { width: w as usize, height: h as usize, px })
        }
        RasterImageFormat::BitmapPremulBgra32 => {
            let (w, h) = (usize::from(width), usize::from(height));
            let bytes = data.get(..w * h * 4)?;
            let px = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| [p[2], p[1], p[0], p[3]].map(|v| f32::from(v) / 255.0))
                .collect();
            Some(Picture { width: w, height: h, px })
        }
        _ => None,
    }
}

/// Draws a glyph picture: the strike nearest `ppem` (the next larger where there is one), placed by
/// its offsets, scaled and turned with `place`; within `clip`.
fn draw_picture(
    target: &mut Raster,
    face: &Face,
    id: GlyphId,
    (place, ppem): (Affine, f32),
    opacity: f32,
    clip: IRect,
) {
    let want = ppem.ceil().clamp(1.0, f32::from(u16::MAX)) as u16;
    let Some(img) = face.glyph_raster_image(id, want) else { return };
    let Some(mut pic) = decode(img.format, img.data, (img.width, img.height)) else { return };
    if pic.width == 0 || pic.height == 0 {
        return;
    }
    // the picture's pixels in font units: its bottom left at its offsets, y up
    let s = f32::from(face.units_per_em().max(1)) / f32::from(img.pixels_per_em.max(1));
    let (ox, oy) = (f32::from(img.x), f32::from(img.y) + pic.height as f32);
    let mut to_px = Affine { a: s, b: 0.0, c: 0.0, d: -s, e: ox * s, f: oy * s }.then(place);
    while to_px.scale_factor() < 0.5 && pic.width > 1 && pic.height > 1 {
        let (w, h) = (pic.width as f32, pic.height as f32);
        pic = pic.halved();
        let grow = Affine { a: w / pic.width as f32, d: h / pic.height as f32, ..Affine::IDENTITY };
        to_px = grow.then(to_px);
    }
    let Some(back) = to_px.inverse() else { return };
    let (w, h) = (pic.width as f32, pic.height as f32);
    let rect = crate::vector::scan::bounds(&[corners(to_px, (0.0, 0.0, w, h))]);
    let n = (rect.width() as usize).saturating_mul(rect.height() as usize);
    if n > MOST_PIXELS {
        return;
    }
    lay_over(target, rect.intersect(clip), opacity, |x, y| {
        let p = back.apply(Vec2::new(x as f32 + 0.5, y as f32 + 0.5));
        pic.sample(p.x, p.y)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn porter_duff_and_blends_mix_as_the_formulas_say() {
        let red = [1.0, 0.0, 0.0, 1.0];
        let half_blue = [0.0, 0.0, 0.5, 0.5];
        assert_eq!(composite(CompositeMode::SourceOver, half_blue, red), [0.5, 0.0, 0.5, 1.0]);
        assert_eq!(composite(CompositeMode::DestinationOver, half_blue, red), red);
        assert_eq!(composite(CompositeMode::SourceIn, half_blue, red), half_blue);
        assert_eq!(composite(CompositeMode::DestinationOut, half_blue, red), [0.5, 0.0, 0.0, 0.5]);
        assert_eq!(composite(CompositeMode::Clear, half_blue, red), [0.0; 4]);
        let m = composite(CompositeMode::Multiply, [0.5, 0.5, 0.5, 1.0], [1.0, 0.5, 0.0, 1.0]);
        assert!((m[0] - 0.5).abs() < 1e-6 && (m[1] - 0.25).abs() < 1e-6 && m[2].abs() < 1e-6);
        let l = composite(CompositeMode::Luminosity, [1.0, 1.0, 1.0, 1.0], [1.0, 0.0, 0.0, 1.0]);
        assert!((lum([l[0], l[1], l[2]]) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn gradients_run_along_their_stops_and_extend() {
        let stops = [(0.0, [0.0, 0.0, 0.0, 1.0]), (1.0, [1.0, 1.0, 1.0, 1.0])];
        assert_eq!(along(&stops, 0.5, GradientExtend::Pad)[0], 0.5);
        assert_eq!(along(&stops, 2.0, GradientExtend::Pad)[0], 1.0);
        assert!((along(&stops, 1.25, GradientExtend::Repeat)[0] - 0.25).abs() < 1e-6);
        assert!((along(&stops, 1.25, GradientExtend::Reflect)[0] - 0.75).abs() < 1e-6);
        // a circle from radius 0 at the middle to 10: halfway out, halfway along
        let c = (Vec2::new(0.0, 0.0), 0.0);
        let t = radial_t(Vec2::new(5.0, 0.0), c, (Vec2::new(0.0, 0.0), 10.0)).unwrap();
        assert!((t - 0.5).abs() < 1e-5);
    }

    #[test]
    fn a_picture_halves_to_the_mean_of_its_pixels_and_samples_between_them() {
        let pic = Picture { width: 2, height: 2, px: vec![[1.0; 4], [0.0; 4], [0.0; 4], [1.0; 4]] };
        assert_eq!(pic.halved().px, vec![[0.5; 4]]);
        assert_eq!(pic.sample(0.5, 0.5), [1.0; 4]);
        assert_eq!(pic.sample(1.0, 0.5), [0.5; 4]);
        // past its edge it fades out
        assert_eq!(pic.sample(-0.5, 0.5), [0.0; 4]);
    }
}
