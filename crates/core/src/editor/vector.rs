//! The editor's tools on vector layers: a vector brush's line or traced shape, the eraser's cut,
//! its trim (with a Vector Stroke brush), and the fill tool's recolouring and new shapes. Strokes
//! show as pixels while drawn and become shapes when the pointer lifts; a trim shows its own way
//! as a line over the canvas.

use tooncraft_engine::brush::{BrushMode, BrushSettings, Dab};
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::fill::VectorFillMode;
use tooncraft_engine::geom::{IRect, Vec2};
use tooncraft_engine::paint::{PaintMode, StrokePaint};
use tooncraft_engine::project::Project;
use tooncraft_engine::raster::{Raster, TILE, farthest_reach, quarter_round};
use tooncraft_engine::transform::Transform;
use tooncraft_engine::vector::live::LiveLine;
use tooncraft_engine::vector::path::Subpath;
use tooncraft_engine::vector::path_layer::PathArt;
use tooncraft_engine::vector::{Paint, VectorArt, VectorShape, tools, trim};

use super::Editor;

/// What a stroke on a vector layer makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum VectorKind {
    /// A line along the stroke, one width throughout (the Vector Stroke brushes).
    Line,
    /// The stroke stamped as a pixel brush would, traced into a filled outline (Vector Shape).
    Shape,
    /// The eraser: the stamped stroke's outline cut out of the shapes.
    Erase,
    /// The eraser with a Vector Stroke brush: the pieces of line it goes across taken, each up to
    /// where its line meets the others.
    Trim,
}

impl VectorKind {
    /// Whether it takes from what is there (and draws nothing).
    pub fn erases(self) -> bool {
        matches!(self, VectorKind::Erase | VectorKind::Trim)
    }

    /// Whether it lays stamps, to be traced when the pointer lifts (else it goes by the pen's way).
    fn stamps(self) -> bool {
        matches!(self, VectorKind::Shape | VectorKind::Erase)
    }
}

/// A stroke on a vector layer under way.
pub(super) struct VectorStroke {
    pub kind: VectorKind,
    /// The line's points so far (canvas pixels).
    points: Vec<Vec2>,
    /// The line's outline as it grows, kept in runs: the next points outline and fill only the
    /// runs near their piece.
    live: LiveLine,
    /// The stroke stamped at full strength, and what stamps it: the outline is traced from it.
    stamp: Raster,
    stamper: Option<StrokePaint>,
    /// The layer's picture before the stroke (the line's previews start from it).
    base: Raster,
    /// The shape's colours, the line's width and look, and where it goes.
    colour: Rgba,
    fill: Option<Rgba>,
    width: f32,
    brush: BrushSettings,
    behind: bool,
    /// The stamp of the layer's picture as the line last left it: while it is still so, the next
    /// points redraw only the tiles their piece of line reaches.
    shown: Option<u64>,
}

/// The colour a vector brush lays: the colour with the brush's opacity range read at the tool's
/// strength.
pub(super) fn brush_colour(colour: Rgba, brush: &BrushSettings, strength: f32) -> Rgba {
    let (lo, hi) = (brush.min_opacity.clamp(0.0, 1.0), brush.max_opacity.clamp(0.0, 1.0));
    colour.with_alpha(colour.a * (lo + (hi - lo) * strength.clamp(0.0, 1.0)))
}

impl VectorStroke {
    pub fn new(
        kind: VectorKind,
        layer: &Raster,
        brush: &BrushSettings,
        colours: (Rgba, Rgba),
        strength: f32,
        width: f32,
    ) -> VectorStroke {
        let (w, h) = (layer.width(), layer.height());
        // the shape is the stamps' cover, laid dry (a wet brush's mix has nothing to pick up there)
        let dry = BrushSettings { wetness: 0.0, ..brush.clone() };
        // the stamps lie as far past the page as the layer's pixels may (its reach) and a quarter
        // page past each edge (a canvas too large to keep pixels past it too): a shape runs on
        // past the edge as a line does, and a cut reaches all the layer shows past the page, as
        // the pixel eraser does. (Only the tiles the stamps reach are kept and traced: a stroke
        // far off past that lays nothing more there.)
        let stamp = Raster::new(w, h).reaching(quarter_round(w, h).union(layer.reach()));
        let stamper =
            kind.stamps().then(|| StrokePaint::new(&stamp, Rgba::BLACK, 1.0, &dry, PaintMode::Paint).reaching_whole());
        let colour = brush_colour(colours.0, brush, strength);
        VectorStroke {
            kind,
            points: Vec::new(),
            live: LiveLine::new(width, brush.line_cap, brush.line_join),
            stamp,
            stamper,
            base: layer.clone(),
            colour,
            fill: brush.auto_fill.then(|| colours.1.with_alpha(colour.a)),
            width,
            brush: brush.clone(),
            behind: brush.draw_behind,
            shown: None,
        }
    }

    /// The same stroke, before any point, stamping within `area` too (in the layer's own pixels,
    /// within its reach) besides its own stroke area: the page's, where the layer's map puts it
    /// (see [`StrokePaint::also_within`]).
    pub fn also_within(mut self, area: IRect) -> VectorStroke {
        self.stamper = self.stamper.map(|s| s.also_within(area));
        self
    }

    /// The kind a stroke of `tool`'s brush makes on a vector layer.
    pub fn kind_for(erasing: bool, brush: &BrushSettings) -> VectorKind {
        match (erasing, brush.mode) {
            (true, BrushMode::VectorStroke) => VectorKind::Trim,
            (true, _) => VectorKind::Erase,
            (false, BrushMode::VectorStroke) => VectorKind::Line,
            _ => VectorKind::Shape,
        }
    }

    /// The line drawn along `points` as it stands.
    fn line(&self, points: &[Vec2]) -> VectorShape {
        let mut shape =
            VectorShape::stroked(points, self.colour, self.width, self.brush.line_cap, self.brush.line_join);
        if let Some(f) = self.fill {
            shape.fill = Paint::Colour(f);
        }
        shape
    }

    /// The whole tiles (canvas pixels, as far as the layer's picture may ever reach) the line can
    /// change in once the points from `had` on join it: round its piece from the point before its
    /// last (its end's cap made a join) and with a fill, round its first point too (the fill's
    /// closing edge moves from the old last point to the new). None for its first points.
    fn changed_tiles(&self, had: usize) -> Option<IRect> {
        if had == 0 {
            return None;
        }
        let mut r = self.line(self.points.get(had.saturating_sub(2)..)?).bounds();
        if self.fill.is_some() {
            let first = self.points.first()?;
            let (x, y) = (first.x.clamp(-1.0e7, 1.0e7), first.y.clamp(-1.0e7, 1.0e7));
            r = r.union(IRect::new(
                x.floor() as i32 - 1,
                y.floor() as i32 - 1,
                x.ceil() as i32 + 1,
                y.ceil() as i32 + 1,
            ));
        }
        // (a piece past the farthest the picture may reach shows only as far as that: told)
        let wanted = r;
        let r = r.intersect(farthest_reach(self.base.width(), self.base.height()));
        if r != wanted {
            tooncraft_engine::raster::note_cut();
        }
        if r.is_empty() {
            return Some(IRect::EMPTY);
        }
        let t = TILE as i32;
        let up = |v: i32| v.div_euclid(t) * t + if v.rem_euclid(t) > 0 { t } else { 0 };
        Some(IRect::new(r.x0.div_euclid(t) * t, r.y0.div_euclid(t) * t, up(r.x1), up(r.y1)))
    }

    /// Auto Fill on a shape's or a cut's stroke: the outline the pen drew (`path`, the layer's
    /// pixels, closed back to its start) filled into the stamped stroke, so that the shape traced
    /// from it is the stroke and all it goes round, in the stroke's colour, and a cut (the eraser
    /// holding a lasso fill) takes all it goes round, as the pixel eraser does (a line fills its
    /// own, see [`VectorStroke::line`]).
    pub fn fill_round(&mut self, path: &[Vec2]) {
        let Some(s) = self.stamper.as_mut() else { return };
        let rect = s.fill_path(path);
        if !rect.is_empty() {
            s.apply(&mut self.stamp, rect);
        }
    }

    /// Takes in new stamps: the line's points, or the stamp; and shows the stroke on `layer` (the
    /// line drawn over the picture as it was; a shape or a cut shows as its painter paints).
    pub fn add(&mut self, dabs: &[Dab], layer: &mut Raster) {
        match self.kind {
            VectorKind::Line => {
                let had = self.points.len();
                self.points.extend(dabs.iter().map(|d| Vec2::new(d.x, d.y)));
                if self.points.len() == had {
                    return;
                }
                self.live.extend(self.points.get(had..).unwrap_or_default());
                let fill = self.fill.map(|f| (f, self.points.as_slice()));
                match self.changed_tiles(had).filter(|_| self.shown == Some(layer.stamp())) {
                    // only the tiles the new piece reaches, put back as they were and the whole
                    // line drawn within them (the same pixels as drawing it all again: a line
                    // that long redrawn at each batch held the frames up longer the longer it got),
                    // from the runs of its outline near them (outlining it all again at each batch
                    // cost as much, 5 ms a pen sample on a PC)
                    Some(tiles) => {
                        // (the picture reaching as far as the new piece goes, as far as it may: a
                        // layer moved, turned or scaled away from the page takes it there too)
                        layer.reach_over(tiles);
                        let reach = layer.reach();
                        let t = TILE as i32;
                        for ty in tiles.y0 / t..tiles.y1 / t {
                            for tx in tiles.x0 / t..tiles.x1 / t {
                                layer.set_tile_at(tx, ty, self.base.tile_at(tx, ty));
                            }
                        }
                        self.live.draw_within(layer, tiles.intersect(reach), self.colour, fill);
                    }
                    None => {
                        let mut shown = self.base.clone();
                        shown.reach_over(self.line(&self.points).bounds());
                        let reach = shown.reach();
                        self.live.draw_within(&mut shown, reach, self.colour, fill);
                        *layer = shown;
                    }
                }
                self.shown = Some(layer.stamp());
            }
            // (nothing on the layer: its way shows over the canvas, see [`Editor::trim_line`])
            VectorKind::Trim => {}
            VectorKind::Shape | VectorKind::Erase => {
                if let Some(s) = self.stamper.as_mut() {
                    let rect = s.add_dabs(dabs);
                    if !rect.is_empty() {
                        s.apply(&mut self.stamp, rect);
                    }
                }
            }
        }
    }

    /// The stroke done: what it does to `art`. Returns whether anything changed.
    pub fn finish(&self, art: &mut VectorArt, merge: bool) -> bool {
        self.finish_where(art, merge).is_some()
    }

    /// The stroke done: what it does to `art`, and where (canvas pixels) its picture may have
    /// changed: the line made, the shapes a cut reached (a cut piece's points fitted again stay
    /// within its tolerance of where they were), anywhere for a shape (it may merge with others).
    /// None when nothing changed.
    pub fn finish_where(&self, art: &mut VectorArt, merge: bool) -> Option<IRect> {
        match self.kind {
            VectorKind::Line => {
                if self.points.is_empty() {
                    return None;
                }
                let mut shape = self.line(&[]);
                let fitted = tools::line_points(&self.points, self.brush.vector_smoothing, self.brush.spacing);
                shape.subpaths = vec![Subpath { points: fitted, closed: false }];
                let area = shape.bounds();
                tools::place(art, shape, self.behind, false);
                Some(area)
            }
            VectorKind::Shape => match tools::traced_shape(&self.stamp, self.colour, self.brush.vector_smoothing) {
                Some(shape) => {
                    tools::place(art, shape, self.behind, merge);
                    Some(IRect::new(-(1 << 30), -(1 << 30), 1 << 30, 1 << 30))
                }
                None => None,
            },
            VectorKind::Erase => {
                let tolerance = tools::outline_tolerance(self.brush.vector_smoothing);
                let cut: Vec<Vec<Vec2>> = tools::trace(&self.stamp, tools::TRACE_THRESHOLD)
                    .iter()
                    .map(|r| tools::simplify_closed(r, tolerance))
                    .filter(|r| r.len() >= 3)
                    .collect();
                let pad = tolerance.clamp(0.0, 1.0e4).ceil() as i32 + 2;
                let grown = |r: IRect| IRect::new(r.x0 - pad, r.y0 - pad, r.x1 + pad, r.y1 + pad);
                let (mut lo, mut hi) = (Vec2::new(f32::MAX, f32::MAX), Vec2::new(f32::MIN, f32::MIN));
                for p in cut.iter().flatten() {
                    (lo, hi) = (Vec2::new(lo.x.min(p.x), lo.y.min(p.y)), Vec2::new(hi.x.max(p.x), hi.y.max(p.y)));
                }
                let clamp = |v: f32| v.clamp(-1.0e9, 1.0e9);
                let reach = grown(IRect::new(
                    clamp(lo.x).floor() as i32,
                    clamp(lo.y).floor() as i32,
                    clamp(hi.x).ceil() as i32,
                    clamp(hi.y).ceil() as i32,
                ));
                let area = art
                    .shapes
                    .iter()
                    .map(|s| s.bounds())
                    .filter(|b| !b.intersect(reach).is_empty())
                    .fold(IRect::EMPTY, IRect::union);
                tools::erase(art, &cut, tolerance).then(|| grown(area))
            }
            VectorKind::Trim => trim::trim_art(art, &self.swipe()),
        }
    }

    /// A trim's way, as the pen went (`path`, the layer's pixels).
    pub fn follow(&mut self, path: &[Vec2]) {
        if self.kind == VectorKind::Trim {
            self.points = path.to_vec();
        }
    }

    /// A trim's way as the line its brush would draw there: fitted with curves as its vector
    /// smoothing has it.
    pub fn swipe(&self) -> Subpath {
        let points = tools::line_points(&self.points, self.brush.vector_smoothing, self.brush.spacing);
        Subpath { points, closed: false }
    }

    /// The tiles (canvas pixels) of `layer` the stroke's preview changed: those no longer the
    /// picture's from before the stroke.
    pub fn shown_area(&self, layer: &Raster) -> IRect {
        let reach = self.base.reach().union(layer.reach());
        let t = TILE as i32;
        let mut area = IRect::EMPTY;
        for ty in reach.y0.div_euclid(t)..=(reach.y1 - 1).div_euclid(t) {
            for tx in reach.x0.div_euclid(t)..=(reach.x1 - 1).div_euclid(t) {
                if layer.tile_version_at(tx, ty) != self.base.tile_version_at(tx, ty) {
                    area = area.union(IRect::new(tx * t, ty * t, (tx + 1) * t, (ty + 1) * t));
                }
            }
        }
        area
    }
}

impl Editor {
    /// Settings › Tools › Brush › Merge Vector Brush Strokes If Possible.
    pub fn set_merge_vector_strokes(&mut self, on: bool) {
        self.merge_vector_strokes = on;
    }

    /// Settings' Only Erase Selected Path Layers: a path layer's or a vector group's eraser cuts
    /// only the path layers selected (unless the group itself is).
    pub fn set_only_erase_paths(&mut self, on: bool) {
        self.only_erase_paths = on;
    }

    /// Settings' Only Smudge Selected Path Layers: the smudge on a vector group pushes only the
    /// path layers selected (unless the group itself is).
    pub fn set_only_smudge_paths(&mut self, on: bool) {
        self.only_smudge_paths = on;
    }

    /// A notice to show for a moment (once), such as a fill that found no closed area.
    pub fn take_notice(&mut self) -> Option<std::borrow::Cow<'static, str>> {
        self.take_timed_notice().map(|(text, _)| text)
    }

    /// As [`Editor::take_notice`], with how long the notice takes to fade (seconds).
    pub fn take_timed_notice(&mut self) -> Option<(std::borrow::Cow<'static, str>, f32)> {
        let fade = self.notice_fade.take().unwrap_or(crate::chrome::NOTICE_SECONDS);
        self.notice.take().map(|text| (text, fade))
    }

    /// The fill tool's tap on the vector layer `target` (canvas point `at`): recolours the shape
    /// under it (and its connected ones of its colour), or fills the closed area round it with a
    /// new shape under the lines around it. False when it did nothing (an open area says so).
    pub(super) fn vector_fill(&mut self, target: tooncraft_engine::project::Id, at: Vec2) -> bool {
        let colour = self.colour;
        let mode = self.fill.vector_mode;
        let Some(layer) = self.current_drawing_mut().and_then(|d| d.layers.iter_mut().find(|l| l.id == target)) else {
            return false;
        };
        let Some(art) = layer.vector.as_mut() else { return false };
        let hit = art.hit(at, 0.0);
        let mut open = false;
        let changed = match (mode, hit) {
            (VectorFillMode::RecolorConnected | VectorFillMode::RecolorTapped, Some(i)) => {
                let reach = tools::recolour_reach(art, i, mode == VectorFillMode::RecolorConnected);
                let mut any = false;
                for j in reach {
                    if let Some(s) = art.shapes.get_mut(j) {
                        any |= tools::recolour(s, colour);
                    }
                }
                any
            }
            _ => match tools::enclosed(art, at) {
                Some((region, lowest)) => {
                    // (under the lines round it, a pixel past their inner edge: no seam along it)
                    let region = tools::reaching_under(&region, tools::FILL_UNDER_LINES);
                    let shape = VectorShape::filled(&region, colour);
                    let at = lowest.min(art.shapes.len());
                    art.shapes.insert(at, shape);
                    true
                }
                None => {
                    open = true;
                    false
                }
            },
        };
        let lines = if open { tools::open_lines(art) } else { Vec::new() };
        if changed {
            layer.redraw();
        }
        if open {
            self.notice = Some(OPEN_AREA.into());
            let index = self.current_drawing().and_then(|d| d.layers.iter().position(|l| l.id == target));
            let world =
                index.and_then(|k| self.drawing_layer_world(k)).unwrap_or(tooncraft_engine::geom::Affine::IDENTITY);
            self.flash_open(lines, world);
        }
        changed
    }

    /// The lines round an area the fill found open (in the space of `world`, which places them on
    /// the canvas), flashed over the canvas from now (see [`FILL_FLASH_SECONDS`]).
    pub(super) fn flash_open(&mut self, lines: Vec<Vec<Vec2>>, world: tooncraft_engine::geom::Affine) {
        let lines: Vec<Vec<Vec2>> =
            lines.into_iter().map(|l| l.into_iter().map(|p| world.apply(p)).collect()).collect();
        self.fill_flash = (!lines.is_empty()).then_some((lines, self.lq.now));
    }

    /// The fill's flash at time `now` (seconds, the editor's clock): the lines on the screen (in
    /// interface units, as the other overlays give theirs) and how opaque they are; none once it
    /// has faded.
    pub fn fill_flash(&self, now: f64) -> Option<(Vec<Vec<Vec2>>, f32)> {
        let (lines, since) = self.fill_flash.as_ref()?;
        let gone = ((now - since) / FILL_FLASH_SECONDS).clamp(0.0, 1.0);
        if gone >= 1.0 || gone.is_nan() {
            return None;
        }
        let m = self.view().to_screen();
        let density = self.viewport.density.max(1e-3);
        let screen = lines.iter().map(|l| l.iter().map(|p| m.apply(*p) * (1.0 / density)).collect()).collect();
        Some((screen, (1.0 - gone) as f32))
    }
}

/// A trim's way over the canvas: this colour (0xRRGGBB) and this wide (interface units).
pub const TRIM_LINE_COLOUR: u32 = 0x00BAFF;
pub const TRIM_LINE_WIDTH: f32 = 1.5;

impl Editor {
    /// Whether the stroke under way is the eraser's trim.
    pub(crate) fn trimming(&self) -> bool {
        self.stroke.as_ref().and_then(|s| s.vector.as_ref()).is_some_and(|v| v.kind == VectorKind::Trim)
    }

    /// The way of the eraser's trim under way on the screen, in interface units: the lines it
    /// crosses are trimmed when the pointer lifts. None for any other stroke.
    pub fn trim_line(&self) -> Option<Vec<Vec2>> {
        let stroke = self.stroke.as_ref().filter(|_| self.trimming())?;
        let m = stroke.back.inverse()?.then(self.view().to_screen());
        let density = self.viewport.density.max(1e-3);
        Some(stroke.builder.path().iter().map(|p| m.apply(*p) * (1.0 / density)).collect())
    }
}

/// The open area's flash: the lines round it drawn this colour (0xRRGGBB, magenta), this wide
/// (interface units), fading out over this long (seconds).
pub const FILL_FLASH_COLOUR: u32 = 0xFF00FF;
pub const FILL_FLASH_WIDTH: f32 = 2.0;
pub const FILL_FLASH_SECONDS: f64 = 2.0;

impl Editor {
    /// The fill tool's tap on path layer or vector group `k` of the current drawing (canvas point
    /// `on_canvas`), working on the path layers of the group it is (or is in; a path layer at the
    /// top level alone): recolours the path under it (and its connected ones of its colour), or
    /// fills the closed area round it with a new path layer of the colour, put where a vector
    /// brush's stroke goes (with Settings' Vector Layer workflow, a new vector layer holding it, at
    /// the group's top). The fill's press makes it one undo step.
    /// False when it did nothing (an open area says so).
    pub(super) fn path_fill(&mut self, k: usize, on_canvas: Vec2) -> bool {
        let (colour, mode, local, fps) =
            (self.colour, self.fill.vector_mode, self.local_frame().unwrap_or(0), self.fps());
        let Some(d) = self.current_drawing() else { return false };
        let group = if d.layers.get(k).is_some_and(|l| l.is_group()) {
            Some(k)
        } else {
            tooncraft_engine::groups::parent(&d.layers, k)
        };
        let members: Vec<usize> = match group {
            Some(g) => tooncraft_engine::groups::children(&d.layers, g)
                .into_iter()
                .filter(|&c| d.layers.get(c).is_some_and(|l| l.visible && l.is_path()))
                .collect(),
            None => vec![k],
        };
        // what they show, in the space they lie in; the tap brought there
        let mut art = VectorArt::default();
        for &c in members.iter().rev() {
            let Some(l) = d.layers.get(c) else { continue };
            let Some(path) = l.path.as_ref() else { continue };
            let mut shape = path.shape_at(&l.keyframes, local).mapped(l.transform_at(local, fps, false).matrix());
            // a clear fill or stroke is none: it neither takes a tap nor closes an area
            for paint in [&mut shape.fill, &mut shape.stroke] {
                if matches!(paint, Paint::Colour(c) if c.a <= 0.0) {
                    *paint = Paint::None;
                }
            }
            art.shapes.push(shape);
        }
        let space = members.first().and_then(|&c| d.layers.get(c)).map(|l| l.groups.clone()).unwrap_or_default();
        let Some(at) = tooncraft_engine::transform::parents_at(&space, local).inverse().map(|b| b.apply(on_canvas))
        else {
            return false;
        };
        // shapes are listed bottom first: shape i is member (count - 1 - i)
        let member_of = |i: usize| members.len().checked_sub(i + 1).and_then(|m| members.get(m)).copied();
        let recolour = matches!(mode, VectorFillMode::RecolorConnected | VectorFillMode::RecolorTapped);
        if recolour && let Some(hit) = art.hit(at, 0.0) {
            let reach = tools::recolour_reach(&art, hit, mode == VectorFillMode::RecolorConnected);
            let targets: Vec<usize> = reach.into_iter().filter_map(member_of).collect();
            // (the fill's press makes it one undo step when it ends)
            let Some(d) = self.current_drawing_mut() else { return false };
            let mut any = false;
            for c in &targets {
                if let Some(l) = d.layers.get_mut(*c)
                    && let Some(path) = l.path.as_mut()
                    && tools::recolour(&mut path.shape, colour)
                {
                    l.redraw();
                    any = true;
                }
            }
            return any;
        }
        let Some((region, _)) = tools::enclosed(&art, at) else {
            self.notice = Some(OPEN_AREA.into());
            // (the paths lie in their group's space, which its parents place on the canvas)
            self.flash_open(tools::open_lines(&art), tooncraft_engine::transform::parents_at(&space, local));
            return false;
        };
        let shape = VectorShape::filled(&region, colour);
        let into_groups = self.vector_groups;
        let e = self;
        {
            if into_groups {
                let Some(at) = e.place_path_stroke(k, false) else { return false };
                let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(at)) else { return false };
                l.path = Some(PathArt { shape, ..PathArt::default() });
                l.redraw();
                if let Some(c) = l.content_centre() {
                    l.transform = Transform::still_at(c);
                }
                return true;
            }
            // a new vector layer at the top of the group (or above the path layer at the top level)
            let name = {
                let Some(d) = e.current_drawing() else { return false };
                Project::free_name("Layer", d.layers.iter().map(|l| l.name.as_str()))
            };
            let mut v = e.project.new_vector_layer(&name);
            v.vector = Some(VectorArt { shapes: vec![shape].into() });
            v.redraw();
            let Some(d) = e.current_drawing_mut() else { return false };
            let (at, depth) = match group {
                Some(g) => (g + 1, d.layers.get(g).map_or(0, |l| l.depth + 1)),
                None => (k, d.layers.get(k).map_or(0, |l| l.depth)),
            };
            v.depth = depth;
            d.layers.insert(at.min(d.layers.len()), v);
            d.settle_groups();
            e.drawing_layer = at;
            true
        }
    }
}

/// The notice an open area gives the fill tool.
pub const OPEN_AREA: &str = "The area isn't closed";

#[cfg(test)]
#[path = "vector_ends_tests.rs"]
mod ends_tests;

#[cfg(test)]
#[path = "vector_line_tests.rs"]
mod line_tests;

#[cfg(test)]
#[path = "vector_erase_tests.rs"]
mod erase_tests;

#[cfg(test)]
#[path = "vector_speed_tests.rs"]
mod speed_tests;

#[cfg(test)]
#[path = "vector_trim_tests.rs"]
mod trim_tests;

#[cfg(test)]
#[path = "vector_tap_tests.rs"]
mod tap_tests;

#[cfg(test)]
#[path = "vector_edge_tests.rs"]
mod edge_tests;

#[cfg(test)]
#[path = "erase_layers_tests.rs"]
mod erase_layers_tests;

#[cfg(test)]
#[path = "reach_tests.rs"]
mod reach_tests;

#[cfg(test)]
mod tests {
    use tooncraft_engine::brush::BrushMode;
    use tooncraft_engine::colour::Rgba;
    use tooncraft_engine::fill::{FillSettings, VectorFillMode};
    use tooncraft_engine::geom::Vec2;
    use tooncraft_engine::project::Project;
    use tooncraft_engine::projfile;

    use crate::editor::{Editor, Tool, Viewport};

    fn editor() -> Editor {
        let mut e = Editor::new(Project::new("t", 200, 100, 24));
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        e
    }

    /// The points `pts` with more put in between, a pixel apart, as a pen gives them.
    fn dense(pts: &[(f32, f32)]) -> Vec<(f32, f32)> {
        let mut out = pts.first().copied().into_iter().collect::<Vec<_>>();
        for w in pts.windows(2) {
            let ((x0, y0), (x1, y1)) = (w[0], w[1]);
            let n = (x1 - x0).hypot(y1 - y0).ceil().max(1.0) as usize;
            out.extend((1..=n).map(|i| {
                let t = i as f32 / n as f32;
                (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t)
            }));
        }
        out
    }

    fn drag(e: &mut Editor, pts: &[(f32, f32)]) -> bool {
        let v = e.view().to_screen();
        let mut it = pts.iter().map(|&(x, y)| v.apply(Vec2::new(x, y)));
        let Some(first) = it.next() else { return false };
        if !e.stroke_begin(first, 1.0) {
            return false;
        }
        for p in it {
            e.stroke_to(p, 1.0);
        }
        e.stroke_end();
        true
    }

    fn tap(e: &mut Editor, x: f32, y: f32) -> bool {
        let p = e.view().to_screen().apply(Vec2::new(x, y));
        let done = e.stroke_begin(p, 1.0);
        e.stroke_end();
        done
    }

    #[test]
    fn the_open_area_flash_lies_over_its_lines_on_a_dense_screen() {
        // 1.5 screen pixels an interface unit: the flash is given in interface units, as every
        // overlay is (the interfaces scale it to the screen), so it lies over its lines there
        let mut e = Editor::new(Project::new("t", 200, 100, 24));
        e.set_viewport(Viewport { width: 450.0, height: 300.0, density: 1.5, insets: [0.0; 4] });
        e.set_now(10.0);
        let corner = Vec2::new(120.0, 80.0);
        e.flash_open(vec![vec![Vec2::new(20.0, 10.0), corner]], tooncraft_engine::geom::Affine::IDENTITY);
        let (lines, _) = e.fill_flash(10.0).expect("the flash");
        let pixels = e.view().to_screen().apply(corner);
        let got = lines.iter().flatten().last().copied().unwrap();
        assert!(got.distance(pixels * (1.0 / 1.5)) < 1e-3, "{got:?} is {pixels:?} in units");
    }

    fn with_mode(e: &mut Editor, mode: BrushMode) {
        let id = e.tool_brush().brush.clone();
        if let Some((c, b)) = e.library.find(&id)
            && let Some(brush) = e.library.get_mut(c, b)
        {
            brush.mode = mode;
        }
    }

    fn layers(e: &Editor) -> Vec<(String, bool)> {
        e.current_drawing()
            .map(|d| d.layers.iter().map(|l| (l.name.clone(), l.is_vector())).collect())
            .unwrap_or_default()
    }

    fn art(e: &Editor) -> tooncraft_engine::vector::VectorArt {
        e.current_drawing().and_then(|d| d.layers.iter().find_map(|l| l.vector.clone())).unwrap_or_default()
    }

    #[test]
    fn a_vector_line_brush_makes_a_vector_layer_and_one_line() {
        let mut e = editor();
        with_mode(&mut e, BrushMode::VectorStroke);
        // over the drawing's pixel layer: a vector layer above it
        assert!(drag(&mut e, &[(20.0, 50.0), (60.0, 40.0), (100.0, 55.0), (150.0, 50.0)]));
        assert_eq!(layers(&e), vec![("Layer 2".to_owned(), true), ("Layer 1".to_owned(), false)]);
        let a = art(&e);
        assert_eq!(a.shapes.len(), 1);
        let s = &a.shapes[0];
        assert!(s.has_stroke() && !s.has_fill());
        assert!(!s.subpaths[0].closed);
        assert_eq!(s.stroke_width, e.brush_size_px());
        // the layer shows it
        let px = e.current_drawing().unwrap().layers[0].pixels.pixel(60, 40);
        assert!(px[3] > 0);
        // one undo takes back the line and the layer
        assert!(e.undo());
        assert_eq!(layers(&e), vec![("Layer 1".to_owned(), false)]);
        // a second line goes on the same vector layer
        assert!(e.redo());
        e.select_drawing_layer(0);
        drag(&mut e, &[(20.0, 80.0), (150.0, 80.0)]);
        assert_eq!(art(&e).shapes.len(), 2);
        assert_eq!(layers(&e).len(), 2);
    }

    /// Clear, from the layer's menu, the row's menu or the row itself, empties a vector layer's
    /// shapes along with its picture: the next stroke shows alone, as on a layer never drawn on,
    /// the cleared lines not back (they came back with it: the stroke draws every shape again). On
    /// a pixel layer the same; and undo brings the cleared lines back.
    #[test]
    fn after_clear_and_a_stroke_only_the_new_stroke_is_there() {
        let old = [[(20.0, 50.0), (150.0, 50.0)], [(20.0, 80.0), (150.0, 80.0)]];
        let new = [(20.0, 20.0), (60.0, 30.0), (150.0, 20.0)];
        for mode in [BrushMode::VectorStroke, BrushMode::Pixel] {
            for clear in ["layer", "row menu", "row"] {
                let mut e = editor();
                with_mode(&mut e, mode);
                for line in &old {
                    e.select_drawing_layer(0);
                    assert!(drag(&mut e, line));
                }
                let row = e.layer;
                let cleared = match clear {
                    "layer" => e.clear_drawing_layer(0),
                    "row menu" => e.clear_chosen_rows(row),
                    _ => e.clear_layer(row),
                };
                assert!(cleared, "{mode:?}, {clear}");
                let layer = &e.current_drawing().unwrap().layers[0];
                assert!(layer.pixels.is_clear() && layer.is_clear(), "{mode:?}, {clear}: nothing left");
                // the new stroke alone on a layer never drawn on (its random stamps seeded alike)
                let mut fresh = editor();
                with_mode(&mut fresh, mode);
                fresh.strokes = e.strokes;
                assert!(drag(&mut fresh, &new));
                let alone = fresh.current_drawing().unwrap().layers[0].pixels.clone();
                e.select_drawing_layer(0);
                assert!(drag(&mut e, &new));
                let layer = &e.current_drawing().unwrap().layers[0];
                if mode == BrushMode::VectorStroke {
                    assert_eq!(layer.vector.as_ref().map(|a| a.shapes.len()), Some(1), "{clear}: the new line alone");
                }
                // the old lines' pixels clear, the new one's there: the picture as the new stroke alone lays it
                assert_eq!(layer.pixels.pixel(100, 50)[3], 0, "{mode:?}, {clear}: an old line back");
                assert_eq!(layer.pixels.pixel(100, 80)[3], 0, "{mode:?}, {clear}: an old line back");
                assert!((12..40).any(|y| layer.pixels.pixel(100, y)[3] > 0), "{mode:?}, {clear}: the new line");
                assert_eq!(layer.pixels.cropped(), alone.cropped(), "{mode:?}, {clear}");
                // undo takes back the stroke, then the Clear: the old lines again
                assert!(e.undo() && e.undo());
                let layer = &e.current_drawing().unwrap().layers[0];
                assert!(layer.pixels.pixel(100, 50)[3] > 0 && layer.pixels.pixel(100, 80)[3] > 0, "{mode:?}, {clear}");
            }
        }
    }

    /// Several drawings picked together and cleared at once stay clear: neither a stroke on one nor
    /// the project saved and opened again brings a cleared line back, on vector or pixel layers
    /// (discord 12-22: a vector layer's did, on both).
    #[test]
    fn several_drawings_cleared_at_once_stay_clear_after_a_stroke_and_a_reopening() {
        let old = [(20.0, 50.0), (150.0, 50.0)];
        for mode in [BrushMode::VectorStroke, BrushMode::Pixel] {
            let mut e = editor();
            with_mode(&mut e, mode);
            assert!(drag(&mut e, &old));
            for _ in 0..2 {
                assert!(e.add_drawing());
                assert!(drag(&mut e, &old));
            }
            let row = e.layer;
            let ids: Vec<_> = e.clip().unwrap().layers[row].drawings.iter().map(|d| d.id).collect();
            assert_eq!(ids.len(), 3);
            let here = e.current_drawing().unwrap().id;
            e.secondary_drawings = ids.iter().copied().filter(|&id| id != here).collect();
            assert!(e.clear_chosen_drawings(), "{mode:?}");
            let old_left = |e: &Editor| {
                let rows = &e.clip().unwrap().layers[row].drawings;
                rows.iter().flat_map(|d| &d.layers).any(|l| l.pixels.pixel(100, 50)[3] > 0)
            };
            let all_clear = |e: &Editor| {
                let rows = &e.clip().unwrap().layers[row].drawings;
                rows.iter().flat_map(|d| &d.layers).all(|l| l.is_clear())
            };
            assert!(all_clear(&e), "{mode:?}");
            // saved so and opened again: nothing back, nor by a stroke made then
            let bytes = projfile::write(&e.project, &e.edit_state(), 0).unwrap();
            let read = projfile::read(&bytes).unwrap();
            let mut again = editor();
            again.open(read.project, &read.state);
            assert!(all_clear(&again), "{mode:?}: back in the opened project");
            with_mode(&mut again, mode);
            for e in [&mut e, &mut again] {
                assert!(drag(e, &[(20.0, 20.0), (150.0, 20.0)]));
                assert!(!old_left(e), "{mode:?}: an old line back with a stroke");
            }
        }
    }

    /// A layer of no kind yet (+ › Layer's) takes a vector brush's kind in place: the line goes on
    /// it, no layer is added above; undone, it is of no kind again.
    #[test]
    fn a_vector_brush_on_a_layer_of_no_kind_makes_it_the_vector_layer() {
        let mut e = editor();
        assert!(e.add_drawing_layer());
        assert!(e.current_drawing().unwrap().layers[0].is_untyped());
        with_mode(&mut e, BrushMode::VectorStroke);
        assert!(drag(&mut e, &[(20.0, 50.0), (60.0, 40.0), (100.0, 55.0), (150.0, 50.0)]));
        assert_eq!(layers(&e), vec![("Layer 2".to_owned(), true), ("Layer 1".to_owned(), false)]);
        assert_eq!(art(&e).shapes.len(), 1);
        assert!(!e.current_drawing().unwrap().layers[0].untyped);
        assert_eq!(e.drawing_layers()[0].kind_label, "Vector Layer");
        assert!(e.undo());
        assert!(e.current_drawing().unwrap().layers[0].is_untyped());
        assert_eq!(layers(&e), vec![("Layer 2".to_owned(), false), ("Layer 1".to_owned(), false)]);
    }

    #[test]
    fn a_vector_shape_brush_traces_its_stroke_and_merges_what_overlaps() {
        let mut e = editor();
        with_mode(&mut e, BrushMode::VectorShape);
        e.set_brush_size(0.03);
        drag(&mut e, &[(30.0, 50.0), (90.0, 50.0)]);
        let a = art(&e);
        assert_eq!(a.shapes.len(), 1);
        assert!(a.shapes[0].has_fill() && !a.shapes[0].has_stroke());
        assert!(a.shapes[0].subpaths.iter().all(|s| s.closed));
        // crossing it in the same colour: still one shape; elsewhere: another
        e.select_drawing_layer(0);
        drag(&mut e, &[(60.0, 20.0), (60.0, 80.0)]);
        assert_eq!(art(&e).shapes.len(), 1);
        drag(&mut e, &[(160.0, 20.0), (160.0, 80.0)]);
        assert_eq!(art(&e).shapes.len(), 2);
        e.set_merge_vector_strokes(false);
        drag(&mut e, &[(150.0, 50.0), (190.0, 50.0)]);
        assert_eq!(art(&e).shapes.len(), 3);
        // a wet brush traces its shape too (its stamps laid dry for the outline)
        let mut e = editor();
        with_mode(&mut e, BrushMode::VectorShape);
        let id = e.tool_brush().brush.clone();
        if let Some(b) = e.library.find(&id).and_then(|(c, b)| e.library.get_mut(c, b)) {
            b.wetness = 0.8;
            b.attack = 0.0;
        }
        e.set_brush_size(0.03);
        drag(&mut e, &[(30.0, 50.0), (90.0, 50.0)]);
        assert_eq!(art(&e).shapes.len(), 1);
    }

    #[test]
    fn a_pixel_brush_on_a_vector_layer_paints_a_new_pixel_layer_and_the_eraser_cuts() {
        let mut e = editor();
        with_mode(&mut e, BrushMode::VectorStroke);
        drag(&mut e, &[(20.0, 50.0), (180.0, 50.0)]);
        with_mode(&mut e, BrushMode::Pixel);
        drag(&mut e, &[(20.0, 20.0), (60.0, 20.0)]);
        assert_eq!(layers(&e).iter().map(|l| l.1).collect::<Vec<_>>(), vec![false, true, false]);
        // the eraser across the line on the vector layer cuts it in two
        e.select_drawing_layer(1);
        e.tap_tool(Tool::Eraser);
        e.set_brush_size(0.02);
        drag(&mut e, &[(100.0, 20.0), (100.0, 80.0)]);
        let a = art(&e);
        assert_eq!(a.shapes.len(), 1);
        assert_eq!(a.shapes[0].subpaths.len(), 2);
        // the smudge pushes a vector layer's points (down across the line's start here), never paints
        e.tap_tool(Tool::Smudge);
        let before = art(&e);
        let down: Vec<(f32, f32)> = (0..=20).map(|i| (21.0, 40.0 + i as f32 * 2.0)).collect();
        assert!(drag(&mut e, &down));
        assert_ne!(art(&e), before);
        assert_eq!(layers(&e).len(), 3);
    }

    /// The current drawing's layers: name, depth, and whether each is a path layer.
    fn tree(e: &Editor) -> Vec<(String, usize, bool)> {
        e.current_drawing()
            .map(|d| d.layers.iter().map(|l| (l.name.clone(), l.depth, l.is_path())).collect())
            .unwrap_or_default()
    }

    #[test]
    fn the_fill_on_path_layers_fills_a_closed_area_with_a_new_path_layer_or_recolours_a_path() {
        let mut e = editor();
        e.set_vector_groups(true);
        with_mode(&mut e, BrushMode::VectorStroke);
        e.set_brush_size(0.01);
        // a closed box of lines: one path layer in a new group
        drag(&mut e, &dense(&[(40.0, 20.0), (120.0, 20.0), (120.0, 80.0), (40.0, 80.0), (40.0, 20.0)]));
        let made = |n: &str, d: usize, p: bool| (n.to_owned(), d, p);
        assert_eq!(tree(&e), [made("Layer 2", 0, false), made("Shape 1", 1, true), made("Layer 1", 0, false)]);
        let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
        e.set_colour(red);
        e.tap_tool(Tool::Fill);
        // inside: a new path layer of the area, filled, right above the path layer chosen
        let steps = e.history.len();
        assert!(tap(&mut e, 80.0, 50.0));
        assert_eq!(e.history.len(), steps + 1);
        assert_eq!(
            tree(&e),
            [made("Layer 2", 0, false), made("Shape 2", 1, true), made("Shape 1", 1, true), made("Layer 1", 0, false)]
        );
        let fill = &e.current_drawing().unwrap().layers[1];
        let shape = &fill.path.as_ref().unwrap().shape;
        assert_eq!(
            (shape.fill.clone(), shape.stroke.clone()),
            (tooncraft_engine::vector::Paint::Colour(red), tooncraft_engine::vector::Paint::None)
        );
        assert!(fill.pixels.pixel(80, 50)[3] > 0 && fill.pixels.pixel(10, 50)[3] == 0);
        // on the line: the path recoloured
        let blue = Rgba::new(0.0, 0.0, 1.0, 1.0);
        e.set_colour(blue);
        e.select_drawing_layer(2);
        assert!(tap(&mut e, 80.0, 20.0));
        let line = &e.current_drawing().unwrap().layers[2];
        assert_eq!(line.path.as_ref().unwrap().shape.stroke, tooncraft_engine::vector::Paint::Colour(blue));
        // outside: an open area does nothing and says so
        e.set_now(10.0);
        assert!(!tap(&mut e, 150.0, 50.0));
        assert_eq!(e.take_notice().as_deref(), Some(super::OPEN_AREA));
        // and flashes the lines round it, magenta, 2 wide, fading over 2 s
        let (lines, alpha) = e.fill_flash(10.0).expect("the flash");
        assert_eq!(alpha, 1.0);
        let m = e.view().to_screen();
        let box_corner = m.apply(Vec2::new(120.0, 80.0));
        let near = |p: &Vec2| p.distance(box_corner) < 4.0 * m.scale_factor();
        assert!(lines.iter().flatten().any(near), "the box's lines, on the screen");
        assert!((e.fill_flash(11.0).unwrap().1 - 0.5).abs() < 1e-4);
        assert!(e.fill_flash(12.0).is_none());
        assert_eq!(
            (super::FILL_FLASH_COLOUR, super::FILL_FLASH_WIDTH, super::FILL_FLASH_SECONDS),
            (0xFF00FF, 2.0, 2.0)
        );
        // with the Vector Layer workflow a vector layer holds the area, at the group's top
        assert!(e.undo() && e.undo());
        e.set_vector_groups(false);
        e.set_colour(red);
        e.select_drawing_layer(0);
        assert!(tap(&mut e, 80.0, 50.0));
        let d = e.current_drawing().unwrap();
        assert!(d.layers[1].is_vector() && d.layers[1].depth == 1);
    }

    /// Vector Shape strokes keep their parts past the page (they were cut at its edge), so lines
    /// meeting past the page close an area the fill then fills; the shape's part past the page
    /// shows on the layer's picture there.
    #[test]
    fn vector_shapes_drawn_past_the_page_close_an_area_there() {
        let mut e = editor();
        with_mode(&mut e, BrushMode::VectorShape);
        e.set_brush_size(0.01);
        // a U: two lines down past the page's bottom (100), joined 15 below it (a stroke is kept
        // as far as a quarter of the page past its edge, 25 here)
        drag(&mut e, &dense(&[(60.0, 20.0), (60.0, 115.0), (140.0, 115.0), (140.0, 20.0)]));
        let a = art(&e);
        assert_eq!(a.shapes.len(), 1);
        let b = a.bounds();
        assert!(b.y1 >= 116 && b.y1 <= 122, "{b:?}");
        let pixels = e.current_drawing().map(|d| d.layers[0].pixels.clone()).unwrap();
        assert!(pixels.pixel_at(100, 115)[3] > 200, "{:?}", pixels.pixel_at(100, 115));
        // closed along the top: filled
        drag(&mut e, &dense(&[(50.0, 20.0), (150.0, 20.0)]));
        e.set_colour(Rgba::new(1.0, 0.0, 0.0, 1.0));
        e.tap_tool(Tool::Fill);
        assert!(tap(&mut e, 100.0, 60.0));
        assert_eq!(e.take_notice(), None);
        let filled = art(&e);
        assert!(
            filled
                .shapes
                .iter()
                .any(|s| s.fill == tooncraft_engine::vector::Paint::Colour(Rgba::new(1.0, 0.0, 0.0, 1.0)))
        );
        // the area reaches past the page, under the line there
        let fill = filled
            .shapes
            .iter()
            .find(|s| s.fill == tooncraft_engine::vector::Paint::Colour(Rgba::new(1.0, 0.0, 0.0, 1.0)));
        assert!(fill.is_some_and(|s| s.bounds().y1 > 108), "{:?}", fill.map(|s| s.bounds()));
    }

    /// A tester's video: on a vector layer, a dot, then a line drawn up past the page's top, cut
    /// at the edge. Either vector brush keeps the line's part past the page (within a quarter of
    /// the page, 25 here, and a pixel more where the bounds round out), on the layer's picture too.
    #[test]
    fn a_vector_line_drawn_up_past_the_page_top_keeps_its_part_there() {
        for mode in [BrushMode::VectorShape, BrushMode::VectorStroke] {
            let mut e = editor();
            with_mode(&mut e, mode);
            e.set_brush_size(0.01);
            drag(&mut e, &dense(&[(40.0, 60.0), (41.0, 60.0)]));
            drag(&mut e, &dense(&[(100.0, 60.0), (100.0, -12.0)]));
            let b = art(&e).bounds();
            assert!(b.y0 <= -10 && b.y0 >= -26, "{mode:?}: {b:?}");
            let pixels = e.current_drawing().map(|d| d.layers[0].pixels.clone()).unwrap();
            let most = (97..=103).map(|x| pixels.pixel_at(x, -8)[3]).max().unwrap_or(0);
            assert!(most > 200, "{mode:?}: {most}");
        }
    }

    /// A tester's video: a vector line drawn on past the page wouldn't erase. The eraser cuts it
    /// wherever it shows there (the 200 × 100 canvas: in the quarter page past its right edge, to
    /// 250, and farther), each cut begun past the page, and clears it from the layer's picture.
    #[test]
    fn the_eraser_cuts_a_vector_line_wherever_it_runs_past_the_page() {
        let mut e = editor();
        with_mode(&mut e, BrushMode::VectorStroke);
        e.set_brush_size_px(3.0);
        drag(&mut e, &dense(&[(150.0, 50.0), (340.0, 50.0)]));
        assert_eq!(art(&e).shapes.len(), 1);
        assert_eq!(art(&e).shapes[0].subpaths.len(), 1);
        let shown = |e: &Editor, x: i32| {
            (48..=52).map(|y| e.current_drawing().unwrap().layers[0].pixels.pixel_at(x, y)[3]).max()
        };
        assert!(shown(&e, 300).is_some_and(|a| a > 200), "{:?}", shown(&e, 300));
        e.select_drawing_layer(0);
        e.tap_tool(Tool::Eraser);
        e.set_brush_size_px(16.0);
        drag(&mut e, &dense(&[(230.0, 20.0), (230.0, 80.0)]));
        assert_eq!(art(&e).shapes.len(), 1);
        assert_eq!(art(&e).shapes[0].subpaths.len(), 2);
        drag(&mut e, &dense(&[(300.0, 20.0), (300.0, 80.0)]));
        assert_eq!(art(&e).shapes[0].subpaths.len(), 3, "{:?}", art(&e).shapes[0].bounds());
        assert!(shown(&e, 300).is_some_and(|a| a < 128), "{:?}", shown(&e, 300));
        assert!(shown(&e, 320).is_some_and(|a| a > 200), "{:?}", shown(&e, 320));
    }

    #[test]
    fn the_fill_tool_recolours_shapes_and_fills_closed_areas() {
        let mut e = editor();
        with_mode(&mut e, BrushMode::VectorStroke);
        e.set_brush_size(0.01);
        // a closed box of lines
        drag(&mut e, &dense(&[(40.0, 20.0), (120.0, 20.0), (120.0, 80.0), (40.0, 80.0), (40.0, 20.0)]));
        e.set_colour(Rgba::new(1.0, 0.0, 0.0, 1.0));
        e.tap_tool(Tool::Fill);
        // inside: a new filled shape under the line
        assert!(tap(&mut e, 80.0, 50.0));
        let a = art(&e);
        assert_eq!(a.shapes.len(), 2);
        assert!(a.shapes[0].has_fill() && a.shapes[1].has_stroke());
        // on the line: recoloured
        e.set_colour(Rgba::new(0.0, 0.0, 1.0, 1.0));
        assert!(tap(&mut e, 80.0, 20.0));
        assert_eq!(art(&e).shapes[1].stroke, tooncraft_engine::vector::Paint::Colour(Rgba::new(0.0, 0.0, 1.0, 1.0)));
        // outside: nothing, and a notice
        assert!(!tap(&mut e, 180.0, 50.0));
        assert_eq!(e.take_notice().as_deref(), Some(super::OPEN_AREA));
        assert_eq!(e.take_notice(), None);
        // adding shapes only: a tap on the fill adds no recolouring
        e.set_fill_settings(FillSettings { vector_mode: VectorFillMode::AddShapes, ..e.fill_settings() });
        let before = art(&e);
        tap(&mut e, 80.0, 50.0);
        assert_eq!(art(&e).shapes[0].fill, before.shapes[0].fill);
    }

    /// A tester filled a ring of a black line with black: a faint light seam showed along the
    /// line's inner edge, where the fill's soft edge met the line's (each covering part of those
    /// pixels, the paper showed through). The fill now reaches a pixel under the line.
    #[test]
    fn a_fill_inside_a_line_leaves_no_seam_along_its_inner_edge() {
        let mut e = editor();
        with_mode(&mut e, BrushMode::VectorStroke);
        e.set_brush_size(0.1);
        e.set_colour(Rgba::BLACK);
        // a ring round (100.4, 50.2), its line's middle 30.3 out (edges between pixels)
        let (cx, cy, r) = (100.4f32, 50.2f32, 30.3f32);
        let ring: Vec<(f32, f32)> = (0..=96)
            .map(|i| {
                let t = i as f32 / 96.0 * std::f32::consts::TAU;
                (cx + r * t.cos(), cy + r * t.sin())
            })
            .collect();
        drag(&mut e, &dense(&ring));
        e.tap_tool(Tool::Fill);
        assert!(tap(&mut e, cx, cy));
        let a = art(&e);
        assert!(a.shapes.len() == 2 && a.shapes[0].has_fill(), "a fill under the line");
        let picture = a.render(200, 100);
        // the line's middle is solid all round (the line is wide enough to say so)
        for i in 0..24 {
            let t = i as f32 / 24.0 * std::f32::consts::TAU;
            let (x, y) = ((cx + r * t.cos()) as u32, (cy + r * t.sin()) as u32);
            assert!(picture.pixel(x, y)[3] >= 250, "the line at {x}, {y}");
        }
        // every pixel inside the line's middle: solid (fill or line or both)
        let mut thinnest = 255u8;
        for y in 0..100u32 {
            for x in 0..200u32 {
                let d = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy);
                if d <= r - 0.5 {
                    thinnest = thinnest.min(picture.pixel(x, y)[3]);
                }
            }
        }
        eprintln!("the thinnest pixel inside the line: alpha {thinnest}");
        assert!(thinnest >= 250, "a seam: alpha {thinnest} inside the line");
        // nothing of the fill past the line's outer edge: the outside as the line alone leaves it
        let line_alone =
            tooncraft_engine::vector::VectorArt { shapes: vec![a.shapes[1].clone()].into() }.render(200, 100);
        for y in 0..100u32 {
            for x in 0..200u32 {
                if (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy) >= r {
                    assert_eq!(picture.pixel(x, y), line_alone.pixel(x, y), "outside at {x}, {y}");
                }
            }
        }
    }
}
