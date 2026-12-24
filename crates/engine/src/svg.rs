//! SVG files taken into a drawing as path layers.
//!
//! The file is read at 72 dots an inch (a point a pixel; its viewBox scaled to its width and
//! height). What it draws becomes a new folded group named after the file, holding one path layer a
//! shape in the file's order (the first at the bottom), every shape in the canvas's coordinates (its
//! groups' transforms carried into its points; the file's groups themselves not kept):
//!
//! - each shape's subpaths become runs of points, every piece a curve (a straight piece's handles a
//!   third of the way along it, a quadratic one raised to a cubic); a closed run's repeated last
//!   point dropped, and pieces of next to no length (its chord's two thirds and its control legs'
//!   third adding up to under a thousandth of a pixel) taken out;
//! - its id names the layer (else "Shape N", N the group's count once it is in); its visibility, its
//!   groups' opacities together (kept within 0 and 1) and its fill (a colour with its alpha, or a
//!   linear or radial gradient: its stops, its line through the shape's coordinates, a radial one
//!   from the middle out to the rim straight below it; its spread and focus left out) as the
//!   layer's; its stroke (colour or gradient, its width scaled as its transform scales on average,
//!   its join and cap) when it has one wider than nothing, else a clear stroke;
//! - a shape filled by the non-zero rule whose fill shows gets its overlaps resolved into closed
//!   outlines (our fill goes by even-odd); if its stroke shows too, the stroke goes on a second
//!   path layer right above it with the path as it was (the first one's stroke clear);
//! - a shape under a clip path is masked by the layer under it (the stroke's own layer isn't); right
//!   under the first of each run of shapes clipped by the same clip path go its shapes as black
//!   path layers used only as a mask (one alone, or several in a group of their own used so).
//!
//! The group is then fitted to the target (the canvas, or what the camera frames): its pivot on
//! the middle of what it holds, laid on the target's middle; shrunk to fit when it is larger (never
//! grown), the size taken as twice its middle (its own width and height when that isn't positive).

use crate::brush::{LineCap, LineJoin};
use crate::colour::Rgba;
use crate::geom::{Affine, IRect, Vec2};
use crate::groups::Group;
use crate::project::{DrawingLayer, Project};
use crate::transform::Transform;
use crate::vector::gradient::{Gradient, GradientKind, Stop};
use crate::vector::path::{PathPoint, Subpath};
use crate::vector::path_layer::PathArt;
use crate::vector::scan::FillRule;
use crate::vector::{Paint, VectorArt, VectorShape, boolean};

/// The resolution physical units are read at: a point is a pixel.
pub const DPI: f32 = 72.0;
/// The name the file's layer and its pieces are given when they have none.
pub const SHAPE: &str = "Shape";
pub const GROUP: &str = "Group";
/// A piece this short (its chord's two thirds and its control legs' third added) is no piece.
const LEAST_PIECE: f32 = 0.001;
/// The most points and shapes one file gives; past them the rest is left out.
const MOST_POINTS: usize = 500_000;
const MOST_SHAPES: usize = 20_000;
/// How closely curves are followed when overlaps are resolved.
const FLATNESS: f32 = 0.2;

/// Why a file couldn't be taken in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SvgError {
    /// Empty, or not an SVG that can be read.
    Unreadable,
}

/// What a clip path clips with: black outlines in the canvas's coordinates, and whether each shows.
type ClipOutlines = Vec<(bool, Vec<Subpath>)>;

/// A shape of the file as it goes in: its style and runs in the canvas's coordinates.
#[derive(Clone, Debug)]
struct Shape {
    id: String,
    visible: bool,
    opacity: f32,
    style: VectorShape,
    /// The fill goes by the non-zero rule.
    non_zero: bool,
    /// The clip path it is under: its id and what it clips with (black outlines in the canvas's
    /// coordinates, and whether each shows).
    clip: Option<(String, ClipOutlines)>,
}

/// What one entry of the group holds, from the bottom up: a path layer, or a group of mask
/// shapes.
enum Entry {
    Layer(DrawingLayer),
    MaskGroup(DrawingLayer, Vec<DrawingLayer>),
}

impl Entry {
    fn id(&self) -> u64 {
        match self {
            Entry::Layer(l) | Entry::MaskGroup(l, _) => l.id,
        }
    }
}

fn affine(t: usvg::Transform) -> Affine {
    Affine { a: t.sx, b: t.ky, c: t.kx, d: t.sy, e: t.tx, f: t.ty }
}

/// How much `m` scales lengths on average (its two axes' scales halved).
fn mean_scale(m: Affine) -> f32 {
    ((m.a * m.a + m.c * m.c).sqrt() + (m.b * m.b + m.d * m.d).sqrt()) * 0.5
}

fn opaque_enough(c: Rgba) -> bool {
    c.a > 0.0
}

/// Whether a paint shows anything: a colour with some alpha, a gradient with a stop that has.
fn shows(p: &Paint) -> bool {
    match p {
        Paint::None => false,
        Paint::Colour(c) => opaque_enough(*c),
        Paint::Gradient(_) => p.gradient().is_some_and(|g| g.stops.iter().any(|s| opaque_enough(s.colour))),
    }
}

fn colour(c: usvg::Color, alpha: f32) -> Rgba {
    Rgba::new(f32::from(c.red) / 255.0, f32::from(c.green) / 255.0, f32::from(c.blue) / 255.0, alpha.clamp(0.0, 1.0))
}

fn stops(list: &[usvg::Stop]) -> Vec<Stop> {
    list.iter()
        .map(|s| Stop { colour: colour(s.color(), s.opacity().get()), at: s.offset().get().clamp(0.0, 1.0) })
        .collect()
}

/// A paint of the file as ours, `m` taking its coordinates to the canvas's; a colour's alpha is
/// `opacity` (a gradient's stops keep their own).
fn paint(p: &usvg::Paint, opacity: f32, m: Affine) -> Paint {
    let point = |g: usvg::Transform, x: f32, y: f32| affine(g).then(m).apply(Vec2::new(x, y));
    match p {
        usvg::Paint::Color(c) => Paint::Colour(colour(*c, opacity)),
        usvg::Paint::LinearGradient(g) => {
            let t = g.transform();
            Paint::of_gradient(&Gradient {
                kind: GradientKind::Linear,
                stops: stops(g.stops()),
                start: point(t, g.x1(), g.y1()),
                end: point(t, g.x2(), g.y2()),
            })
        }
        usvg::Paint::RadialGradient(g) => {
            let t = g.transform();
            Paint::of_gradient(&Gradient {
                kind: GradientKind::Radial,
                stops: stops(g.stops()),
                start: point(t, g.cx(), g.cy()),
                end: point(t, g.cx(), g.cy() + g.r().get()),
            })
        }
        usvg::Paint::Pattern(_) => Paint::None,
    }
}

/// The runs of `path` in the canvas's coordinates (`m`), every piece a cubic.
fn runs(path: &usvg::tiny_skia_path::Path, m: Affine, budget: &mut usize) -> Vec<Subpath> {
    use usvg::tiny_skia_path::PathSegment;
    let mut out = Vec::new();
    // as the points of cubic pieces: the start, then two handles and an end a piece
    let mut pts: Vec<Vec2> = Vec::new();
    let at = |p: usvg::tiny_skia_path::Point| m.apply(Vec2::new(p.x, p.y));
    for seg in path.segments() {
        let cur = pts.last().copied();
        match seg {
            PathSegment::MoveTo(p) => {
                finish(&mut pts, false, &mut out, budget);
                pts.push(at(p));
            }
            PathSegment::LineTo(p) => {
                let q = at(p);
                let c = cur.unwrap_or(q);
                let d = (q - c) * (1.0 / 3.0);
                pts.extend([c + d, q - d, q]);
            }
            PathSegment::QuadTo(h, p) => {
                let (h, q) = (at(h), at(p));
                let c = cur.unwrap_or(q);
                pts.extend([c + (h - c) * (2.0 / 3.0), q + (h - q) * (2.0 / 3.0), q]);
            }
            PathSegment::CubicTo(a, b, p) => pts.extend([at(a), at(b), at(p)]),
            PathSegment::Close => {
                // closed by a straight piece back to its start (of no length when it is there)
                if let (Some(c), Some(&s)) = (cur, pts.first()) {
                    let d = (s - c) * (1.0 / 3.0);
                    pts.extend([c + d, s - d, s]);
                }
                finish(&mut pts, true, &mut out, budget);
            }
        }
    }
    finish(&mut pts, false, &mut out, budget);
    out
}

/// The run of cubic pieces `pts` (taken, leaving it empty) added to `out` as points with their
/// handles: a closed run's repeated last point dropped, its handle in going to the first point,
/// and pieces of next to no length taken out.
fn finish(pts: &mut Vec<Vec2>, closed: bool, out: &mut Vec<Subpath>, budget: &mut usize) {
    let pts = std::mem::take(pts);
    if pts.is_empty() || !(pts.len() - 1).is_multiple_of(3) || pts.iter().any(|p| !p.is_finite()) {
        return;
    }
    let pieces = (pts.len() - 1) / 3;
    if pieces + 1 > *budget {
        *budget = 0;
        return;
    }
    let handle = |p: Option<&Vec2>, at: Vec2| p.copied().filter(|q| *q != at);
    let mut points: Vec<PathPoint> = (0..=pieces)
        .filter_map(|k| {
            let at = *pts.get(3 * k)?;
            let outward = if k < pieces { handle(pts.get(3 * k + 1), at) } else { None };
            let inward = if k > 0 { handle(pts.get(3 * k - 1), at) } else { None };
            Some(PathPoint { at, inward, outward })
        })
        .collect();
    // a closed run back at its start: its last point is its first
    if closed
        && points.len() > 1
        && let (Some(first), Some(last)) = (points.first().map(|p| p.at), points.last().copied())
        && first == last.at
    {
        points.pop();
        if let Some(p) = points.first_mut() {
            p.inward = last.inward.map(|h| h - last.at + p.at).filter(|h| *h != p.at);
        }
    }
    // pieces of next to no length out, the point after one taking the handle in of the one
    // before it
    let mut i = 0;
    while i < points.len() && points.len() > 1 {
        let n = points.len();
        if i + 1 >= n && !closed {
            break;
        }
        let (Some(a), Some(b)) = (points.get(i).copied(), points.get((i + 1) % n).copied()) else { break };
        let (p0, p3) = (a.at, b.at);
        let (p1, p2) = (a.outward.unwrap_or(p0), b.inward.unwrap_or(p3));
        let measure = (p0 - p3).length() * (2.0 / 3.0)
            + ((p1 - p0).length() + (p2 - p1).length() + (p3 - p2).length()) * (1.0 / 3.0);
        if measure < LEAST_PIECE {
            points.remove(i);
            let m = points.len();
            if let Some(p) = points.get_mut(i % m) {
                p.inward = a.inward.map(|h| h - a.at + p.at).filter(|h| *h != p.at);
            }
            if i >= m && !closed {
                break;
            }
        } else {
            i += 1;
        }
    }
    if points.is_empty() {
        return;
    }
    *budget = budget.saturating_sub(points.len());
    out.push(Subpath { points, closed });
}

/// The area outlines `pieces` cover (each an outer edge then its holes).
fn area(pieces: &boolean::Pieces) -> f32 {
    let ring = |r: &Vec<Vec2>| {
        let n = r.len();
        (0..n)
            .filter_map(|i| Some((*r.get(i)?, *r.get((i + 1) % n)?)))
            .map(|(a, b)| a.x * b.y - b.x * a.y)
            .sum::<f32>()
            .abs()
            * 0.5
    };
    pieces.iter().map(|p| p.iter().enumerate().map(|(k, r)| if k == 0 { ring(r) } else { -ring(r) }).sum::<f32>()).sum()
}

/// A fill by the non-zero rule as runs our even-odd fill shows the same: all closed, kept as they
/// are when the two rules agree, else the outlines of what they cover (overlaps resolved).
fn even_odd(subpaths: Vec<Subpath>) -> Vec<Subpath> {
    let loops: Vec<Vec<Vec2>> = subpaths.iter().map(|s| s.flatten(FLATNESS)).filter(|o| o.len() >= 3).collect();
    let non_zero = boolean::union(&loops, FillRule::NonZero);
    let odd = boolean::union(&loops, FillRule::EvenOdd);
    let (a, b) = (area(&non_zero), area(&odd));
    if (a - b).abs() <= 0.5 + a.abs() * 1e-4 {
        return subpaths.into_iter().map(|s| Subpath { closed: true, ..s }).collect();
    }
    boolean::outlines(&non_zero).iter().filter(|o| o.len() >= 3).map(|o| Subpath::polygon(o)).collect()
}

/// The shapes a clip path clips with: black outlines in the canvas's coordinates (`m` taking the
/// clipped group's coordinates there), each with whether it shows.
fn clip_shapes(clip: &usvg::ClipPath, m: Affine, budget: &mut usize) -> ClipOutlines {
    fn walk(g: &usvg::Group, m: Affine, out: &mut ClipOutlines, budget: &mut usize) {
        for child in g.children() {
            match child {
                usvg::Node::Group(sub) => walk(sub, affine(sub.transform()).then(m), out, budget),
                usvg::Node::Path(p) => {
                    let r = runs(p.data(), m, budget);
                    if !r.is_empty() {
                        out.push((p.is_visible(), r));
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(clip.root(), affine(clip.transform()).then(m), &mut out, budget);
    out
}

/// The file's shapes in its order, each with the nearest opacity set round it (its own, else its
/// nearest group's: never multiplied), each under the nearest clip path round it.
fn gather(
    g: &usvg::Group,
    opacity: f32,
    clip: Option<&(String, ClipOutlines)>,
    out: &mut Vec<Shape>,
    budget: &mut usize,
) {
    for child in g.children() {
        if out.len() >= MOST_SHAPES || *budget == 0 {
            return;
        }
        match child {
            usvg::Node::Group(sub) => {
                // a shape's own opacity comes as a group of its own round it: the nearest one set
                // (below 1) is the one taken
                let own_opacity = sub.opacity().get();
                let opacity = if own_opacity < 1.0 { own_opacity } else { opacity };
                let own =
                    sub.clip_path().map(|c| (c.id().to_owned(), clip_shapes(c, affine(sub.abs_transform()), budget)));
                gather(sub, opacity, own.as_ref().or(clip), out, budget);
            }
            usvg::Node::Path(p) => {
                let m = affine(p.abs_transform());
                let subpaths = runs(p.data(), m, budget);
                if subpaths.is_empty() {
                    continue;
                }
                let (fill, non_zero) = match p.fill() {
                    Some(f) => (paint(f.paint(), f.opacity().get(), m), f.rule() == usvg::FillRule::NonZero),
                    None => (Paint::None, true),
                };
                let scale = mean_scale(m);
                let (stroke, stroke_width, join, cap) = match p.stroke() {
                    Some(s) => (
                        paint(s.paint(), s.opacity().get(), m),
                        s.width().get() * scale,
                        match s.linejoin() {
                            usvg::LineJoin::Round => LineJoin::Round,
                            usvg::LineJoin::Bevel => LineJoin::Bevel,
                            _ => LineJoin::Miter,
                        },
                        match s.linecap() {
                            usvg::LineCap::Round => LineCap::Round,
                            usvg::LineCap::Square => LineCap::Square,
                            usvg::LineCap::Butt => LineCap::Butt,
                        },
                    ),
                    // no stroke: a clear one of the file's default width
                    None => (Paint::None, scale, LineJoin::Miter, LineCap::Butt),
                };
                let stroke_width = if stroke_width.is_finite() { stroke_width.clamp(0.0, 1.0e5) } else { 0.0 };
                // a stroke of no width shows nothing
                let stroke = if stroke_width > 0.0 { stroke } else { Paint::None };
                let style = VectorShape { subpaths, fill, stroke, stroke_width, join, cap, ..VectorShape::default() };
                out.push(Shape {
                    id: p.id().to_owned(),
                    visible: p.is_visible(),
                    opacity: opacity.clamp(0.0, 1.0),
                    style,
                    non_zero,
                    clip: clip.cloned(),
                });
            }
            _ => {}
        }
    }
}

/// A paint with its gradient's points scaled by `s` about the canvas's corner.
fn scaled_paint(p: &Paint, s: f32) -> Paint {
    match p.gradient() {
        Some(g) => Paint::of_gradient(&Gradient { start: g.start * s, end: g.end * s, ..g }),
        None => p.clone(),
    }
}

fn scaled(shape: &VectorShape, s: f32) -> VectorShape {
    let mut out = shape.mapped(Affine::scale(s));
    out.fill = scaled_paint(&shape.fill, s);
    out.stroke = scaled_paint(&shape.stroke, s);
    out
}

/// A new path layer of `style`, its pivot on its middle.
fn path_layer(project: &mut Project, name: &str, style: VectorShape, visible: bool, opacity: f32) -> DrawingLayer {
    let mut l = project.new_path_layer(name, PathArt { shape: style, ..PathArt::default() });
    l.visible = visible;
    l.opacity = opacity;
    l.settle_pivot();
    l
}

/// `text` with every element set not to display (`display="none"`, or `display:none` in its
/// style) set hidden instead, so it comes in as a hidden layer rather than not at all. An element
/// that already says how visible it is keeps its own word on that.
fn shown_as_hidden(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let (before, tag_on) = rest.split_at(open);
        out.push_str(before);
        let end = tag_on.find('>').map_or(tag_on.len(), |e| e + 1);
        let (tag, after) = tag_on.split_at(end);
        let compact: String = tag.chars().filter(|c| !c.is_whitespace()).collect();
        let none = compact.contains("display=\"none\"")
            || compact.contains("display='none'")
            || compact.contains("display:none");
        if none && !tag.contains("visibility") {
            let tag = tag
                .replace("display=\"none\"", "visibility=\"hidden\"")
                .replace("display='none'", "visibility='hidden'")
                .replace("display:none", "visibility:hidden")
                .replace("display: none", "visibility: hidden");
            out.push_str(&tag);
        } else {
            out.push_str(tag);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The name a layer that has none takes in a list of `count` (once it is in).
fn numbered(id: &str, count: usize) -> String {
    if id.is_empty() { format!("{SHAPE} {count}") } else { id.to_owned() }
}

/// The SVG file `bytes` (named `name`, after which its group is named) as layers to put at the
/// top of a drawing: the group first, then what it holds, in the drawing's order (top first),
/// depths from 0; fitted into `target` (`[x0, y0, x1, y1]`: the canvas, or what the camera
/// frames).
pub fn import(
    project: &mut Project,
    bytes: &[u8],
    name: &str,
    target: [f32; 4],
) -> Result<Vec<DrawingLayer>, SvgError> {
    import_while(project, bytes, name, target, &mut |_| true).map(Option::unwrap_or_default)
}

/// As [`import`], `go_on` asked before each shape's layer is made how far it is (0 to 1): none once
/// it says no.
pub fn import_while(
    project: &mut Project,
    bytes: &[u8],
    name: &str,
    target: [f32; 4],
    go_on: &mut dyn FnMut(f32) -> bool,
) -> Result<Option<Vec<DrawingLayer>>, SvgError> {
    if bytes.is_empty() {
        return Err(SvgError::Unreadable);
    }
    // pictures inside the file are left out: none is read (nor any file it names)
    let options = usvg::Options {
        dpi: DPI,
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..usvg::Options::default()
    };
    // shapes set not to display are kept, hidden (the reader would leave them out)
    let tree = match std::str::from_utf8(bytes) {
        Ok(text) => usvg::Tree::from_str(&shown_as_hidden(text), &options),
        Err(_) => usvg::Tree::from_data(bytes, &options),
    }
    .map_err(|_| SvgError::Unreadable)?;
    let mut budget = MOST_POINTS;
    let mut shapes = Vec::new();
    gather(tree.root(), 1.0, None, &mut shapes, &mut budget);
    let own_size = Vec2::new(tree.size().width(), tree.size().height());

    // the fit: twice the middle of what the shapes reach (or the file's own size) against the target
    let reach = shapes
        .iter()
        .map(|s| s.style.bounds())
        .chain(shapes.iter().filter_map(|s| s.clip.as_ref()).flat_map(|(_, c)| {
            c.iter().map(|(_, r)| VectorShape { subpaths: r.clone(), ..VectorShape::default() }.bounds())
        }))
        .fold(IRect::EMPTY, IRect::union);
    let middle = if reach.is_empty() {
        own_size * 0.5
    } else {
        Vec2::new((reach.x0 + reach.x1) as f32 / 2.0, (reach.y0 + reach.y1) as f32 / 2.0)
    };
    let size = if middle.x > 0.0 && middle.y > 0.0 { middle * 2.0 } else { own_size };
    let [x0, y0, x1, y1] = target;
    let room = Vec2::new((x1 - x0).max(1.0), (y1 - y0).max(1.0));
    let fit = if size.x <= room.x && size.y <= room.y || size.x <= 0.0 || size.y <= 0.0 {
        1.0
    } else {
        (room.x / size.x).min(room.y / size.y)
    };
    let fit = if fit.is_finite() && fit > 0.0 { fit } else { 1.0 };

    // our layers draw within the canvas in their own space: a file larger than the target is
    // shrunk in its points (the group left at its size) so none of it is cut
    let shrink = |s: &VectorShape| if fit < 1.0 { scaled(s, fit) } else { s.clone() };
    let mut entries: Vec<Entry> = Vec::new();
    // the runs of clipped shapes: each clip path's id and the first layer it clips
    let mut runs_of: Vec<(String, u64, ClipOutlines)> = Vec::new();
    let count = shapes.len().max(1) as f32;
    for (k, shape) in shapes.into_iter().enumerate() {
        if !go_on(k as f32 / count) {
            return Ok(None);
        }
        let mut style = shrink(&shape.style);
        let fill_shows = shows(&style.fill);
        let stroke_shows = shows(&style.stroke) && style.stroke_width > 0.0;
        let resolve = shape.non_zero && fill_shows;
        let split = resolve && stroke_shows;
        let original = style.subpaths.clone();
        if resolve {
            style.subpaths = even_odd(std::mem::take(&mut style.subpaths));
        }
        // split, the fill's layer keeps a path layer's own stroke: clear, of no width
        let mut fill_style = style.clone();
        if split {
            fill_style.stroke = Paint::None;
            fill_style.stroke_width = 0.0;
            (fill_style.join, fill_style.cap) = (LineJoin::Miter, LineCap::Butt);
        }
        let mut layer =
            path_layer(project, &numbered(&shape.id, entries.len() + 1), fill_style, shape.visible, shape.opacity);
        if let Some((id, outlines)) = &shape.clip {
            layer.masking.clipped = true;
            if runs_of.last().is_none_or(|(last, _, _)| last != id) {
                let outlines = outlines
                    .iter()
                    .map(|(v, r)| (*v, r.iter().map(|s| s.mapped(Affine::scale(fit.min(1.0)))).collect()))
                    .collect();
                runs_of.push((id.clone(), layer.id, outlines));
            }
        }
        entries.push(Entry::Layer(layer));
        if split {
            let stroke_style = VectorShape { subpaths: original, fill: Paint::None, ..style };
            let stroke = path_layer(
                project,
                &numbered(&shape.id, entries.len() + 1),
                stroke_style,
                shape.visible,
                shape.opacity,
            );
            entries.push(Entry::Layer(stroke));
        }
    }
    // each run's clip shapes right under its first layer
    for (_, first, outlines) in runs_of {
        let Some(at) = entries.iter().position(|e| e.id() == first) else { continue };
        let black =
            |r: Vec<Subpath>| VectorShape { subpaths: r, fill: Paint::Colour(Rgba::BLACK), ..VectorShape::default() };
        let entry = if outlines.is_empty() {
            // a clip path of nothing: nothing put under them
            continue;
        } else if outlines.len() == 1 {
            let Some((visible, r)) = outlines.into_iter().next() else { continue };
            let mut l = path_layer(project, &numbered("", entries.len() + 1), black(r), visible, 1.0);
            l.masking.hidden = true;
            Entry::Layer(l)
        } else {
            let mut group = project.new_layer_group(GROUP);
            group.masking.hidden = true;
            let inside: Vec<DrawingLayer> = outlines
                .into_iter()
                .enumerate()
                .map(|(k, (visible, r))| path_layer(project, &numbered("", k + 1), black(r), visible, 1.0))
                .collect();
            Entry::MaskGroup(group, inside)
        };
        entries.insert(at, entry);
    }

    // the group round them: folded, named after the file, its pivot on the middle of what it holds
    // laid on the target's middle
    let name = name.trim();
    let mut group = project.new_layer_group(if name.is_empty() { GROUP } else { name });
    group.group = Some(Group { collapsed: true, ..Group::default() });
    let held = VectorArt {
        shapes: entries
            .iter()
            .flat_map(|e| match e {
                Entry::Layer(l) => vec![l],
                Entry::MaskGroup(_, inside) => inside.iter().collect(),
            })
            .filter_map(|l| l.path.as_ref().map(|p| p.shape.clone()))
            .collect(),
    }
    .bounds();
    let pivot = if held.is_empty() {
        middle * fit.min(1.0)
    } else {
        Vec2::new((held.x0 + held.x1) as f32 / 2.0, (held.y0 + held.y1) as f32 / 2.0)
    };
    group.transform =
        Transform { position: Vec2::new((x0 + x1) / 2.0, (y0 + y1) / 2.0), pivot: Some(pivot), ..Transform::default() };
    // the drawing's order: top first
    let mut out = vec![group];
    for e in entries.into_iter().rev() {
        match e {
            Entry::Layer(mut l) => {
                l.depth = 1;
                out.push(l);
            }
            Entry::MaskGroup(mut g, inside) => {
                g.depth = 1;
                out.push(g);
                out.extend(inside.into_iter().rev().map(|mut l| {
                    l.depth = 2;
                    l
                }));
            }
        }
    }
    Ok(Some(out))
}

#[cfg(test)]
mod tests;
