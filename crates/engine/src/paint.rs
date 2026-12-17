//! Painting a stroke onto a pixel layer.
//!
//! A stroke gathers its stamps' coverage in a mask of its own and the layer is worked out again
//! from its picture before the stroke wherever the mask changed. Each stamp's coverage is its
//! shape (the exact round, or a shape picture turned, flipped and inverted as the brush says, with
//! its fall-off) times a grain on each stamp; it adds its flow toward the stamp's opacity ceiling,
//! so the mask never passes the most opacity asked for there, however often the stroke crosses
//! itself. A second brush's stamps gather in a second mask, combined with the first by the dual
//! brush's blend mode; a grain over the whole stroke is laid on the combined mask. The stroke's
//! colour then goes over the picture at the mask times the stroke's strength, by the brush's blend
//! mode (or behind it, or erasing it). Stamps of their own colour (colour dynamics) leave their
//! colour in a colour buffer kept beside the mask. A wet brush works on the picture itself instead,
//! through the wet mix (see [`crate::wet`]). With Auto Fill the outline the pen drew is filled too.

use crate::brush::blend;
use crate::brush::textures::{self, BrushTexture, TextureKind};
use crate::brush::{BlendMode, BrushSettings, Dab, GrainMode, dab_coverage};
use crate::colour::Rgba;
use crate::geom::{IRect, Vec2};
use crate::raster::{Raster, TILE};
use crate::wet::WetMix;

/// What a stroke does to the layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintMode {
    Paint,
    Erase,
}

const MASK_LEN: usize = (TILE * TILE) as usize;

/// How a stroke's stamps build up where they cross.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BuildUp {
    /// Each laid over what the stroke has, held to its opacity (the app's own brushes).
    #[default]
    Capped,
    /// None over another: each pixel keeps the strongest stamp laid on it.
    Strongest,
    /// Each adds less the more is there: by its opacity of what is left, squared.
    Gradual,
}

/// How one brush's stamps look: its shape and its grain.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Look {
    /// None for the exact round.
    shape: Option<&'static BrushTexture>,
    /// A set of pictures of the stroke's own (a brush engine's tips), each stamp laying the one it
    /// names: none, the shape alone.
    tips: &'static [&'static BrushTexture],
    /// How its stamps build up.
    build: BuildUp,
    /// The round's own picture, which a smooth round stamp reads drawn at its size as other shapes
    /// are (its edge a pixel of that size in; none without anti-aliasing: the exact round).
    round: Option<&'static BrushTexture>,
    inverted: bool,
    flip_x: bool,
    flip_y: bool,
    anti_aliasing: bool,
    /// None for no grain (the plain one).
    grain: Option<&'static BrushTexture>,
    grain_per_stroke: bool,
    /// The grain picture's side on the canvas, pixels: its own size times the scale.
    grain_tile: f32,
    grain_inverted: bool,
    brightness: f32,
    contrast: f32,
    grain_blend: BlendMode,
    /// A grain over the whole stroke bites this deep.
    depth: f32,
    /// The brush's spacing (a share of its size), which sets how many stamps a wet mix lays a pass.
    spacing: f32,
}

impl Look {
    pub(crate) fn of(b: &BrushSettings) -> Look {
        let shape = textures::find_or_default(&b.shape, TextureKind::Shape);
        let grain = textures::find_or_default(&b.grain, TextureKind::Grain);
        Look {
            shape: (shape.id != crate::brush::ROUND_SHAPE).then_some(shape),
            tips: &[],
            build: BuildUp::Capped,
            round: (shape.id == crate::brush::ROUND_SHAPE && b.anti_aliasing).then_some(shape),
            inverted: b.shape_inverted,
            flip_x: b.shape_flip_x,
            flip_y: b.shape_flip_y,
            anti_aliasing: b.anti_aliasing,
            grain: (grain.side() > 1).then_some(grain),
            grain_per_stroke: b.grain_mode == GrainMode::PerStroke,
            grain_tile: grain.tile() as f32 * b.grain_scale.clamp(0.1, 10.0),
            grain_inverted: b.grain_inverted,
            brightness: b.grain_brightness.clamp(-1.0, 1.0),
            contrast: b.grain_contrast.clamp(-1.0, 1.0),
            grain_blend: b.grain_blend_mode,
            depth: b.grain_depth.clamp(0.0, 1.0),
            spacing: b.spacing,
        }
    }

    /// The brush's spacing, a share of its size.
    pub(crate) fn spacing(&self) -> f32 {
        self.spacing
    }

    /// The same look laying `tips` (a brush engine's pictures), each stamp the one it names (its
    /// [`Dab::tip`], the last for one past them); none: its shape.
    pub(crate) fn with_tips(self, tips: &'static [&'static BrushTexture]) -> Look {
        Look { tips, ..self }
    }

    /// The same look, its stamps building up as `build` says.
    pub(crate) fn building(self, build: BuildUp) -> Look {
        Look { build, ..self }
    }

    /// The picture `dab` is laid from: the one of the stroke's tips it names, else the shape (none
    /// for the exact round).
    fn shape_of(&self, dab: &Dab) -> Option<&'static BrushTexture> {
        match self.tips.len() {
            0 => self.shape,
            n => self.tips.get(usize::from(dab.tip).min(n - 1)).copied(),
        }
    }

    /// How far from a stamp's middle (radius `radius`) its shape can lay anything, along its own
    /// turned and squashed axes in units of the radius (as the length of (u, v)): a little past
    /// the round's soft rim, or past the farthest drawn pixel of its pictures; endless (its whole
    /// square) when inverted.
    pub(crate) fn round_reach(&self, radius: f32) -> f32 {
        let r = radius.max(1e-4);
        if self.inverted {
            f32::INFINITY
        } else if self.pictured() {
            self.shape.into_iter().chain(self.tips.iter().copied()).map(drawn_reach).fold(0.0, f32::max) + 3.0 / r
        } else {
            (r + 2.0) / r
        }
    }

    /// Whether any stamp is laid from a picture.
    fn pictured(&self) -> bool {
        self.shape.is_some() || !self.tips.is_empty()
    }

    /// The grain's value at (`x`, `y`) (pixels of the grain's own size from its origin): inverted
    /// when asked, its brightness added, then its contrast's curve.
    pub(crate) fn grain_at(&self, grain: &BrushTexture, x: f32, y: f32) -> f32 {
        let mut g = grain.sample(x / self.grain_tile, y / self.grain_tile);
        if self.grain_inverted {
            g = 1.0 - g;
        }
        let g = (g + self.brightness).clamp(0.0, 1.0);
        const K: f32 = 259.0 / 255.0;
        let c = self.contrast.clamp(-1.0, 1.0);
        ((g - 0.5) * K * (1.0 + c) / (K - c) + 0.5).clamp(0.0, 1.0)
    }

    /// Where a stamp's grain is read at canvas point (`px`, `py`) in it (for [`Look::grain_at`]):
    /// as far as the stamp's movement fixed to the canvas, the rest fixed to the stamp (one grain
    /// picture across the stamp at a scale of 1).
    pub(crate) fn stamp_grain_point(
        &self,
        grain: &BrushTexture,
        dab: &Dab,
        (cos, sin): (f32, f32),
        px: f32,
        py: f32,
    ) -> (f32, f32) {
        let r = dab.radius.max(1e-4);
        let (dx, dy) = (px - dab.x, py - dab.y);
        let u = ((dx * cos + dy * sin) / r + 1.0) / 2.0;
        let v = ((-dx * sin + dy * cos) / r + 1.0) / 2.0;
        let side = grain.tile() as f32;
        let m = dab.grain_movement.clamp(0.0, 1.0);
        ((1.0 - m) * u * side + m * px, (1.0 - m) * v * side + m * py)
    }

    /// The grain bitten into each stamp, if the brush has one per stamp.
    pub(crate) fn stamp_grain(&self) -> Option<&'static BrushTexture> {
        self.grain.filter(|_| !self.grain_per_stroke)
    }

    /// How the grain bites (its blend mode).
    pub(crate) fn grain_mode(&self) -> BlendMode {
        self.grain_blend
    }

    /// Whether its stamps are the plain round (no picture, not inverted).
    pub(crate) fn is_round(&self) -> bool {
        !self.pictured() && !self.inverted
    }

    /// How far a stamp of `radius` can reach from its centre.
    pub(crate) fn reach(&self, radius: f32) -> f32 {
        if self.pictured() || self.inverted {
            radius * std::f32::consts::SQRT_2
        } else if self.round.is_some() {
            // read between the drawn pixels, a round fades half of one past its edge
            radius + 1.0
        } else {
            radius
        }
    }

    /// How far across (pixels, before the stamp's aspect) a stamp of `radius` read from a picture can
    /// lay anything from its middle, along its turned axes: its square's half side, and the half
    /// pixel of its drawn size that `cell` fades past it; none for the exact round (it lays a disc,
    /// [`Look::reach`] holds it). See [`Ready::span`].
    fn square_reach(&self, radius: f32, cell: Option<&crate::brush::atlas::ShapeCell>) -> Option<f32> {
        if !self.pictured() && cell.is_none() {
            return None;
        }
        let n = cell.map_or(0.0, |c| c.size() as f32);
        let past = if n > 0.0 { 1.0 / n } else { 0.0 };
        Some(radius.max(1e-4) * (1.0 + past))
    }

    /// The shape drawn at `dab`'s whole-pixel size, for [`Look::coverage`] (none for a stamp
    /// without anti-aliasing, or one as large as its picture: read from the picture; a smooth round
    /// from [`ROUND_DRAWN_MOST`] across is worked out, its edge where the drawn one's would be).
    pub(crate) fn cell(&self, dab: &Dab) -> Option<std::sync::Arc<crate::brush::atlas::ShapeCell>> {
        let round = self.round.filter(|_| dab.radius * 2.0 < ROUND_DRAWN_MOST);
        self.shape_of(dab)
            .or(round)
            .filter(|_| self.anti_aliasing)
            .and_then(|s| crate::brush::atlas::cell(s, dab.radius * 2.0))
    }

    /// The radius a round stamp's edge lies at: a smooth one's a pixel of its drawn size in, half
    /// each side (as its drawn picture's edges lie at the outer pixels' middles).
    // (const already: the lint misreads the Android target's thread locals)
    #[allow(clippy::missing_const_for_thread_local)]
    fn round_edge(&self, radius: f32) -> f32 {
        let Some(shape) = self.round else { return radius };
        // asked for every pixel of a stamp: the last stamp's answer kept
        thread_local! {
            static LAST: std::cell::Cell<(u32, usize, f32)> = const { std::cell::Cell::new((u32::MAX, 0, 0.0)) };
        }
        let side = shape.side();
        LAST.with(|last| {
            let (bits, s, edge) = last.get();
            if bits == radius.to_bits() && s == side {
                return edge;
            }
            let n = crate::brush::atlas::level_for(radius * 2.0, side) as f32;
            let edge = radius * (n - 1.0).max(0.0) / n.max(1.0);
            last.set((radius.to_bits(), side, edge));
            edge
        })
    }

    /// The stamp's coverage at offset (`dx`, `dy`) from its centre, before any grain (a stamp
    /// stretched by tilt as wide as its size and as tall as its aspect says), its shape read from
    /// `cell` when it has one (see [`Look::cell`]).
    pub(crate) fn coverage(
        &self,
        dab: &Dab,
        cell: Option<&crate::brush::atlas::ShapeCell>,
        cos: f32,
        sin: f32,
        dx: f32,
        dy: f32,
    ) -> f32 {
        let r = dab.radius.max(1e-4);
        let aspect = dab.aspect.clamp(1e-3, 1.0);
        let mut u = (dx * cos + dy * sin) / r;
        let mut v = (-dx * sin + dy * cos) / (r * aspect);
        if self.flip_x != dab.flip[0] {
            u = -u;
        }
        if self.flip_y != dab.flip[1] {
            v = -v;
        }
        let inside = u.abs() <= 1.0 && v.abs() <= 1.0;
        let c = match self.shape_of(dab) {
            // the smooth round drawn at its size (squashed as other shapes are)
            None if cell.is_some() => cell.map_or(0.0, |c| c.sample((u + 1.0) / 2.0, (v + 1.0) / 2.0)),
            // squashed, the round's edge is measured across its short side
            None if aspect < 1.0 => dab_coverage(u.hypot(v) * r * aspect, self.round_edge(dab.radius) * aspect, 0.0),
            None => dab_coverage(dx.hypot(dy), self.round_edge(dab.radius), 0.0),
            Some(shape) => {
                let small = if dab.radius < 0.5 { (dab.radius * 2.0).powi(2) } else { 1.0 };
                let (u, v) = ((u + 1.0) / 2.0, (v + 1.0) / 2.0);
                let value = match cell {
                    _ if !self.anti_aliasing => crate::brush::atlas::hard_sample(shape, dab.radius * 2.0, u, v),
                    Some(c) => c.sample(u, v),
                    None => shape.sample(u, v),
                };
                value * small
            }
        };
        let c = if self.inverted { if inside { 1.0 - c } else { 0.0 } } else { c };
        // made hard where its engine says, by its own threshold rather than the brush's half
        if let Some(hard) = dab.made_hard(c) {
            hard
        } else if self.anti_aliasing {
            c
        } else if c >= 0.5 {
            1.0
        } else {
            0.0
        }
    }
}

/// A smooth round this many pixels across or more is worked out rather than read from its drawn
/// picture (the same edge, a pixel of its drawn size in; far quicker for large stamps).
pub(crate) const ROUND_DRAWN_MOST: f32 = 32.0;

type Mask = Vec<Option<Box<[f32]>>>;
type ColourTiles = Vec<Option<Box<[[f32; 3]]>>>;

/// The tiles a stroke may paint: the layer's stroke area (its canvas and a quarter of it past each
/// edge, see [`Raster::stroke_area`]), or for an eraser its whole reach (see
/// [`StrokePaint::reaching_whole`]), as a grid whose first tile is (`x0`, `y0`), either negative
/// as the area goes past the canvas's top left.
#[derive(Clone, Copy, Debug)]
struct Grid {
    x0: i32,
    y0: i32,
    cols: u32,
    rows: u32,
    /// The pixels it may paint.
    area: IRect,
}

impl Grid {
    fn of(picture: &Raster) -> Grid {
        Grid::over(picture.stroke_area())
    }

    fn over(area: IRect) -> Grid {
        let t = TILE as i32;
        let (x0, y0) = (area.x0.div_euclid(t), area.y0.div_euclid(t));
        let (x1, y1) = ((area.x1 - 1).div_euclid(t) + 1, (area.y1 - 1).div_euclid(t) + 1);
        Grid { x0, y0, cols: (x1 - x0).max(1) as u32, rows: (y1 - y0).max(1) as u32, area }
    }

    fn len(&self) -> usize {
        self.cols as usize * self.rows as usize
    }

    /// Tile (`tx`, `ty`)'s place in the grid, none outside it.
    fn index(&self, tx: i32, ty: i32) -> Option<usize> {
        let (i, j) = (i64::from(tx) - i64::from(self.x0), i64::from(ty) - i64::from(self.y0));
        (i >= 0 && j >= 0 && i < i64::from(self.cols) && j < i64::from(self.rows))
            .then(|| j as usize * self.cols as usize + i as usize)
    }

    /// The tile at `index`.
    fn tile(&self, index: usize) -> (i32, i32) {
        let c = self.cols.max(1) as usize;
        (self.x0 + (index % c) as i32, self.y0 + (index / c) as i32)
    }

    /// The tiles `rect` touches within the grid's area, with their places.
    fn tiles_in(&self, rect: IRect) -> impl Iterator<Item = (usize, i32, i32)> + use<> {
        let g = *self;
        crate::raster::tiles_over(rect.intersect(self.area))
            .filter_map(move |(tx, ty)| g.index(tx, ty).map(|i| (i, tx, ty)))
    }
}

/// A stroke being painted on one pixel layer.
#[derive(Clone, Debug)]
pub struct StrokePaint {
    before: Raster,
    /// The tiles it may paint (its masks' places).
    grid: Grid,
    /// Coverage 0..1 per pixel, by tile (row by row), for the tiles a stamp touched.
    mask: Mask,
    /// The second brush's mask, when there is one, its look, and how it combines with the first.
    second: Option<(Mask, Look, BlendMode)>,
    /// Each pixel's colour (straight sRGB), where stamps carry colours of their own.
    colours: Option<ColourTiles>,
    /// The stamps' own colours came with them (a brush engine's), not from the brush's colour
    /// dynamics: each goes over the stroke's colour as far as the stamp covers, as paint over paint.
    over: bool,
    look: Look,
    colour: Rgba,
    strength: f32,
    mode: PaintMode,
    blend: BlendMode,
    behind: bool,
    gamma: bool,
    touched: IRect,
    /// Where it was asked to lay besides its own area (see [`StrokePaint::also_within`]), past its
    /// picture's reach too: a stamp there that it can't lay counts as left out (see
    /// [`crate::raster::cut_here`]), not as one off the layer's area.
    wanted: IRect,
    /// A selection's mask the stroke stays inside (the layer's size, coverage in its alpha): no
    /// pixel takes more of the stroke than the mask covers it.
    clip: Option<Raster>,
    /// The layer's transparency is locked: the stroke changes only the colour of what is there.
    keep_alpha: bool,
    /// A wet brush's stroke: the picture as it paints it, and its wet mix.
    wet: Option<Box<(Raster, WetMix)>>,
    /// Each stamp works out every pixel of the box it is laid in, those at its cap and those past its
    /// turned square too (a test's yardstick: they come out the same).
    every_pixel: bool,
    /// Its stamps are laid by this thread alone, whatever their pixels (a test's yardstick: shared
    /// among threads they come out the same).
    alone: bool,
    /// The tiles whose coverage changed since they were last worked out on the layer, and those
    /// where the layer shows stamps laid for showing only (see [`StrokePaint::show_instead`]).
    changed_tiles: Vec<bool>,
    shown_tiles: Vec<usize>,
    /// The brush's id: what its strokes learnt of where their large batches are laid quicker is
    /// kept by it (see [`Chooser`]).
    brush_id: String,
}

impl StrokePaint {
    /// A stroke of `brush` on a layer whose picture is `before`, laid at the brush's least opacity
    /// and as far toward its greatest as `strength` says.
    pub fn new(before: &Raster, colour: Rgba, strength: f32, brush: &BrushSettings, mode: PaintMode) -> StrokePaint {
        let grid = Grid::of(before);
        let tiles = grid.len();
        let varies = brush.colour_jitter > 0.0
            || brush.colour_pressure != 0.0
            || brush.hue_jitter > 0.0
            || brush.saturation_jitter > 0.0
            || brush.brightness_jitter > 0.0;
        let erasing = brush.blend_mode == BlendMode::Erase || mode == PaintMode::Erase;
        // (a dual brush paints dry: its wet mix is off while the second brush is on)
        let wet = (brush.wetness > 0.0 && !erasing && brush.dual.is_none())
            .then(|| Box::new((before.clone(), WetMix::brush(colour))));
        let stroke = StrokePaint {
            before: before.clone(),
            grid,
            mask: vec![None; tiles],
            second: brush.dual.as_ref().map(|d| (vec![None; tiles], Look::of(d), brush.dual_blend_mode)),
            colours: varies.then(|| vec![None; tiles]),
            over: false,
            look: Look::of(brush),
            colour: colour.clamped(),
            strength: {
                let s = if strength.is_finite() { strength.clamp(0.0, 1.0) } else { 1.0 };
                let (lo, hi) = (brush.min_opacity.clamp(0.0, 1.0), brush.max_opacity.clamp(0.0, 1.0));
                lo.min(hi) + (hi - lo.min(hi)) * s
            },
            mode: if brush.blend_mode == BlendMode::Erase { PaintMode::Erase } else { mode },
            blend: brush.blend_mode,
            behind: brush.draw_behind,
            gamma: brush.gamma_correct,
            touched: IRect::EMPTY,
            wanted: IRect::EMPTY,
            clip: None,
            keep_alpha: false,
            wet,
            every_pixel: false,
            alone: false,
            changed_tiles: vec![false; tiles],
            shown_tiles: Vec::new(),
            brush_id: brush.id.clone(),
        };
        if erasing { stroke.reaching_whole() } else { stroke }
    }

    /// The same stroke, before any stamp, laying as far as its picture may hold pixels (its reach,
    /// see [`Raster::reach`]) and not only its stroke area: an eraser takes away all that shows past
    /// the page, a stroke's part there and a picture dropped farther, as a vector eraser's cut does
    /// (it lays nothing new there, so a giant one makes the picture no larger).
    pub fn reaching_whole(mut self) -> StrokePaint {
        let grid = Grid::over(self.before.reach());
        let tiles = grid.len();
        self.grid = grid;
        self.mask = vec![None; tiles];
        if let Some((m, _, _)) = self.second.as_mut() {
            *m = vec![None; tiles];
        }
        if let Some(c) = self.colours.as_mut() {
            *c = vec![None; tiles];
        }
        self.changed_tiles = vec![false; tiles];
        self.shown_tiles.clear();
        self
    }

    /// The same stroke, before any stamp, laying within `area` too (in the layer's own pixels,
    /// within its reach, see [`Raster::reach`]) besides what it lays within already: the page's
    /// stroke area where the layer's map puts it, so that a layer moved, turned or scaled keeps
    /// what is drawn on the page and a quarter page round it wherever its own canvas lies (its
    /// picture made to reach over it first, as far as a picture may: see [`Raster::reach_toward`]).
    /// What it is asked to lay there past its reach is left out (counted: see
    /// [`crate::raster::cut_here`]).
    pub fn also_within(mut self, area: IRect) -> StrokePaint {
        self.wanted = self.wanted.union(area);
        let area = self.grid.area.union(area.intersect(self.before.reach()));
        if area == self.grid.area {
            return self;
        }
        let grid = Grid::over(area);
        let tiles = grid.len();
        self.grid = grid;
        self.mask = vec![None; tiles];
        if let Some((m, _, _)) = self.second.as_mut() {
            *m = vec![None; tiles];
        }
        if let Some(c) = self.colours.as_mut() {
            *c = vec![None; tiles];
        }
        self.changed_tiles = vec![false; tiles];
        self.shown_tiles.clear();
        if let Some(w) = self.wet.as_mut() {
            w.1.also_within(area);
        }
        self
    }

    /// The stroke with every stamp working out every pixel it reaches (see
    /// [`StrokePaint::every_pixel`]).
    #[cfg(test)]
    fn working_out_every_pixel(mut self) -> StrokePaint {
        self.every_pixel = true;
        self
    }

    /// The stroke with its stamps laid by this thread alone (see [`StrokePaint::alone`]).
    #[cfg(test)]
    fn laying_alone(mut self) -> StrokePaint {
        self.alone = true;
        self
    }

    /// Whether the stroke paints through the wet mix.
    pub fn is_wet(&self) -> bool {
        self.wet.is_some()
    }

    /// The same stroke laying `tips` (a brush engine's pictures) in place of its brush's shape, and
    /// its second brush laying `second` in place of its own (none: as it is), each stamp the one it
    /// names (see [`Dab::tip`]).
    pub fn with_tips(
        mut self,
        tips: &'static [&'static BrushTexture],
        second: &'static [&'static BrushTexture],
    ) -> StrokePaint {
        if !tips.is_empty() {
            self.look = self.look.with_tips(tips);
        }
        if let Some((_, look, _)) = self.second.as_mut()
            && !second.is_empty()
        {
            *look = look.with_tips(second);
        }
        self
    }

    /// The same stroke, its stamps building up as `first` says, its second brush's as `second`.
    pub fn building(mut self, first: BuildUp, second: BuildUp) -> StrokePaint {
        self.look = self.look.building(first);
        if let Some((_, look, _)) = self.second.as_mut() {
            *look = look.building(second);
        }
        self
    }

    /// The stroke on a layer whose transparency is locked: each pixel keeps its alpha and takes
    /// the stroke's colour over its own as far as the stroke covers it (none where it is clear).
    /// Erasing erases as it would unlocked (the opaque picture erased, then its alpha laid back
    /// on, comes to the same).
    pub fn keeping_alpha(mut self) -> StrokePaint {
        self.keep_alpha = self.mode != PaintMode::Erase;
        self
    }

    /// The stroke kept inside a selection's `mask` (a picture of the layer's size whose alpha is
    /// the coverage; another size is left out).
    pub fn held_in(mut self, mask: Raster) -> StrokePaint {
        if (mask.width(), mask.height()) == (self.before.width(), self.before.height()) {
            self.clip = Some(mask);
        }
        self
    }

    /// A stroke of plain round stamps.
    pub fn round(before: &Raster, colour: Rgba, strength: f32, mode: PaintMode) -> StrokePaint {
        StrokePaint::new(before, colour, strength, &BrushSettings::new_brush(), mode)
    }

    /// The layer's picture before the stroke.
    pub fn before(&self) -> &Raster {
        &self.before
    }

    /// The memory its coverage holds (bytes): a place for each tile it may paint and the masks and
    /// colours of those it painted (not its picture before, shared with the layer's).
    pub fn held_bytes(&self) -> u64 {
        let slot = std::mem::size_of::<Option<Box<[f32]>>>();
        let masks = |m: &Mask| m.len() * slot + m.iter().flatten().count() * MASK_LEN * 4;
        let second = self.second.as_ref().map_or(0, |(m, _, _)| masks(m));
        let colours = self.colours.as_ref().map_or(0, |c| {
            c.len() * std::mem::size_of::<Option<Box<[[f32; 3]]>>>() + c.iter().flatten().count() * MASK_LEN * 12
        });
        (masks(&self.mask) + second + colours + self.changed_tiles.len()) as u64
    }

    /// Everything the stroke has touched so far.
    pub fn touched(&self) -> IRect {
        self.touched
    }

    /// The pixels the stroke may paint, in the layer's own: its canvas and a quarter of it past
    /// each edge (see [`Raster::stroke_area`]); an eraser's, the layer's whole reach.
    pub fn area(&self) -> IRect {
        self.grid.area
    }

    /// Whether `dabs` hold stamps and every one lies wholly off the layer's area (its canvas and a
    /// quarter of it past each edge, in its own pixels; an eraser's, its reach), so that none of
    /// them lays anything.
    pub fn outside(&self, dabs: &[Dab]) -> bool {
        let bounds = self.grid.area;
        let wanted = self.wanted;
        let mut any = false;
        for dab in dabs {
            if !(dab.x.is_finite()
                && dab.y.is_finite()
                && dab.radius.is_finite()
                && dab.flow > 0.0
                && dab.opacity > 0.0)
            {
                continue;
            }
            let look = match (&self.second, dab.second) {
                (Some((_, look, _)), true) => *look,
                (None, true) => continue,
                _ => self.look,
            };
            any = true;
            let rect = IRect::around(Vec2::new(dab.x, dab.y), look.reach(dab.radius).max(0.5));
            if !rect.intersect(bounds).is_empty() || !rect.intersect(wanted).is_empty() {
                return false;
            }
        }
        any
    }

    /// Counts it as left out (see [`crate::raster::cut_here`]) when any of `dabs` reaches where it
    /// was asked to lay but past its picture's reach (an eraser, or a stroke keeping the
    /// picture's alpha, has nothing to change there).
    fn note_left_out(&self, dabs: &[Dab]) {
        if self.wanted.is_empty() || self.mode == PaintMode::Erase || self.keep_alpha {
            return;
        }
        let left_out = dabs.iter().any(|dab| {
            if !(dab.x.is_finite() && dab.y.is_finite() && dab.radius.is_finite() && dab.flow > 0.0) {
                return false;
            }
            let look = if dab.second { self.second.as_ref().map_or(self.look, |(_, l, _)| *l) } else { self.look };
            let wanted = IRect::around(Vec2::new(dab.x, dab.y), look.reach(dab.radius).max(0.5)).intersect(self.wanted);
            !wanted.is_empty() && wanted.intersect(self.grid.area) != wanted
        });
        if left_out {
            crate::raster::note_cut();
        }
    }

    /// Adds `dabs` to the mask and returns the pixels whose coverage changed. A wet brush's stamps
    /// (those of one pen sample) are laid through the wet mix on the stroke's own picture.
    pub fn add_dabs(&mut self, dabs: &[Dab]) -> IRect {
        self.note_left_out(dabs);
        if let Some((work, mix)) = self.wet.as_deref_mut() {
            let changed = mix.lay(work, &self.look, dabs, self.strength, self.keep_alpha);
            self.touched = self.touched.union(changed);
            return changed;
        }
        let bounds = self.grid.area;
        let base = [self.colour.r, self.colour.g, self.colour.b];
        // stamps of their own colour where the brush's settings vary none (a brush engine's, a
        // picture tip's colours) keep it beside the mask from the first of them on
        if self.colours.is_none() && dabs.iter().any(|d| d.colour.is_some() || d.behind) {
            self.colours = Some(vec![None; self.grid.len()]);
            self.over = true;
        }
        // the stamps that can lay something, each made ready once
        let mut ready = Vec::with_capacity(dabs.len());
        for dab in dabs {
            if !(dab.x.is_finite()
                && dab.y.is_finite()
                && dab.radius.is_finite()
                && dab.flow > 0.0
                && dab.opacity > 0.0)
            {
                continue;
            }
            let look = match (&self.second, dab.second) {
                (Some((_, look, _)), true) => *look,
                (None, true) => continue,
                _ => self.look,
            };
            let area = IRect::around(Vec2::new(dab.x, dab.y), look.reach(dab.radius).max(0.5)).intersect(bounds);
            if area.is_empty() {
                continue;
            }
            let cell = look.cell(dab);
            ready.push(Ready {
                dab: *dab,
                look,
                area,
                // the stamp's own colour
                colour: dab.colour.map_or(base, |c| [c.r, c.g, c.b]),
                turn: dab.angle.sin_cos(),
                grain: look.grain.filter(|_| !look.grain_per_stroke && dab.grain_depth > 0.0),
                square: look.square_reach(dab.radius, cell.as_deref()),
                cell,
                cap: dab.opacity.clamp(0.0, 1.0),
                flow: dab.flow.max(0.0),
                over: self.over,
            });
        }
        // each tile the stamps reach, with the stamps reaching it in their order: a pixel takes its
        // stamps in the same order however the tiles are shared out, so the mask comes out the same
        let mut reached: Vec<(usize, u32)> = Vec::new();
        for (k, r) in ready.iter().enumerate() {
            reached.extend(self.grid.tiles_in(r.area).map(|(index, _, _)| (index, k as u32)));
        }
        reached.sort_by_key(|&(index, _)| index);
        let mut tiles: Vec<TileWork> = Vec::new();
        for (index, k) in reached {
            match tiles.last_mut() {
                Some(t) if t.index == index => t.stamps.push(k),
                _ => tiles.push(TileWork::new(index, self.grid.tile(index), k)),
            }
        }
        // their masks (and colours) taken out of the stroke while they are laid, made where first
        // reached
        for t in &mut tiles {
            let seconds = t.stamps.iter().any(|&k| ready.get(k as usize).is_some_and(|r| r.dab.second));
            let firsts = t.stamps.iter().any(|&k| ready.get(k as usize).is_some_and(|r| !r.dab.second));
            let fresh = || Some(vec![0.0; MASK_LEN].into_boxed_slice());
            if firsts {
                t.mask = self.mask.get_mut(t.index).map(|s| s.take().or_else(fresh)).unwrap_or_default();
                t.colours = self
                    .colours
                    .as_mut()
                    .and_then(|c| c.get_mut(t.index))
                    .map(|s| s.take().unwrap_or_else(|| vec![base; MASK_LEN].into_boxed_slice()));
            }
            if seconds && let Some((m, _, _)) = self.second.as_mut() {
                t.second = m.get_mut(t.index).map(|s| s.take().or_else(fresh)).unwrap_or_default();
            }
        }
        // a large batch of a plain smooth brush's stamps may go to the GPU, where there is one (the
        // same steps, the mask within a level), when the stroke has found it the quicker there (see
        // [`Chooser`]); the processor lays the rest (a hard-edged brush's stamps too: a pixel on its
        // threshold could fall either side), and any batch the GPU refuses
        // (a brush engine's stroke stays here too: its stamps' own tips, flips and thresholds and how
        // they build up are the processor's alone)
        let own = self.look.tips.is_empty()
            && self.look.build == BuildUp::Capped
            && ready.iter().all(|r| r.dab.flip == [false; 2] && r.dab.made_hard(0.0).is_none());
        let smooth = !self.every_pixel
            && !self.alone
            && self.look.anti_aliasing
            && self.colours.is_none()
            && self.second.is_none()
            && own;
        let reach = if smooth { tiles.iter().map(|t| t.reach(&ready)).sum::<usize>() } else { 0 };
        // (the work: what can still change, below which the processor lays the batch untimed)
        let work = (smooth && reach >= gpu_from()).then(stamper).flatten().map(|s| (open_work(&tiles, &ready), s));
        // (the time laying it goes on the stamps' clock, the processor's or the GPU's)
        let laying = std::time::Instant::now();
        let mut laid_on_gpu = false;
        let tiles = match work.filter(|(work, _)| *work >= gpu_from() as f64) {
            Some((work, stamper)) => {
                let size = ready.iter().map(|r| r.dab.radius * 2.0).fold(1.0, f32::max);
                let key = (self.brush_id.clone(), size.log2().floor() as i32);
                let mut chooser = learnt(&key);
                let (gpu, probe) = chooser.pick();
                let started = std::time::Instant::now();
                let (tiles, on_gpu, warming) = if gpu {
                    let open = open_tiles(&tiles, &ready);
                    match lay_on_gpu(tiles, &ready, &self.look, stamper.as_ref(), &open) {
                        Ok((laid, warming)) => (laid, true, warming),
                        Err(tiles) => (lay_tiles(tiles, &ready, &self.before, false, false), false, false),
                    }
                } else {
                    (lay_tiles(tiles, &ready, &self.before, false, false), false, false)
                };
                // (a batch the GPU warmed up on says nothing of its time: it is tried again)
                if !warming {
                    chooser.tell(on_gpu, probe && on_gpu == gpu, work, started.elapsed().as_secs_f64());
                    learn(key, chooser);
                }
                laid_on_gpu = on_gpu;
                tiles
            }
            None => lay_tiles(tiles, &ready, &self.before, self.every_pixel, self.alone),
        };
        stamps_took(laid_on_gpu, laying.elapsed());
        let mut changed = IRect::EMPTY;
        for t in tiles {
            if let (Some(m), Some(slot)) = (t.mask, self.mask.get_mut(t.index)) {
                *slot = Some(m);
            }
            if let (Some(m), Some((second, _, _))) = (t.second, self.second.as_mut())
                && let Some(slot) = second.get_mut(t.index)
            {
                *slot = Some(m);
            }
            if let (Some(c), Some(colours)) = (t.colours, self.colours.as_mut())
                && let Some(slot) = colours.get_mut(t.index)
            {
                *slot = Some(c);
            }
            if !t.laid.is_empty()
                && let Some(c) = self.changed_tiles.get_mut(t.index)
            {
                *c = true;
            }
            changed = changed.union(t.laid);
        }
        self.touched = self.touched.union(changed);
        changed
    }

    /// Lays `dabs` onto `target` (the layer being painted) for showing only: the stroke itself is
    /// left as it was, so working the returned pixels out again ([`StrokePaint::apply`]) takes
    /// them away. A wet stroke shows none.
    pub fn show(&mut self, dabs: &[Dab], target: &mut Raster) -> IRect {
        self.show_instead(dabs, target, IRect::EMPTY)
    }

    /// As [`StrokePaint::show`], what was shown before (`shown`, the pixels it returned) taken
    /// away in the same pass: the pixels worked out once (a big brush's reach ahead is shown again
    /// at every pen sample). The returned pixels are what shows now.
    pub fn show_instead(&mut self, dabs: &[Dab], target: &mut Raster, shown: IRect) -> IRect {
        if self.wet.is_some() || dabs.is_empty() {
            self.take_shown_away(target, shown);
            return IRect::EMPTY;
        }
        // the tiles the stamps can reach, kept as they are
        let bounds = self.grid.area;
        let mut reach = IRect::EMPTY;
        for d in dabs.iter().filter(|d| d.x.is_finite() && d.y.is_finite() && d.radius.is_finite()) {
            let look = match (&self.second, d.second) {
                (Some((_, look, _)), true) => *look,
                _ => self.look,
            };
            reach = reach.union(IRect::around(Vec2::new(d.x, d.y), look.reach(d.radius).max(0.5)).intersect(bounds));
        }
        if reach.is_empty() {
            self.take_shown_away(target, shown);
            return IRect::EMPTY;
        }
        let tiles: Vec<usize> = self.grid.tiles_in(reach).map(|(i, _, _)| i).collect();
        let kept = |m: &Mask| tiles.iter().map(|&i| m.get(i).cloned().flatten()).collect::<Vec<_>>();
        let mask = kept(&self.mask);
        let second = self.second.as_ref().map(|(m, _, _)| kept(m));
        let colours =
            self.colours.as_ref().map(|c| tiles.iter().map(|&i| c.get(i).cloned().flatten()).collect::<Vec<_>>());
        let touched = self.touched;
        let changed = self.add_dabs(dabs);
        // worked out once: the tiles these stamps changed, and those the last showing changed
        let was_shown = std::mem::take(&mut self.shown_tiles);
        let now_shown: Vec<usize> =
            self.changed_tiles.iter().enumerate().filter(|(_, c)| **c).map(|(i, _)| i).collect();
        let mut work = now_shown.clone();
        work.extend(was_shown.iter().copied().filter(|i| !now_shown.contains(i)));
        if was_shown.is_empty() && !shown.is_empty() {
            work.extend(self.grid.tiles_in(shown).map(|(i, _, _)| i));
        }
        let grid = self.grid;
        self.apply_tiles(target, work.into_iter().map(|i| grid.tile(i)));
        self.shown_tiles = now_shown;
        // the stroke as it was
        let put = |m: &mut Mask, kept: Vec<Option<Box<[f32]>>>| {
            for (&i, t) in tiles.iter().zip(kept) {
                if let Some(slot) = m.get_mut(i) {
                    *slot = t;
                }
            }
        };
        put(&mut self.mask, mask);
        if let (Some((m, _, _)), Some(kept)) = (self.second.as_mut(), second) {
            put(m, kept);
        }
        if let (Some(c), Some(kept)) = (self.colours.as_mut(), colours) {
            for (&i, t) in tiles.iter().zip(kept) {
                if let Some(slot) = c.get_mut(i) {
                    *slot = t;
                }
            }
        }
        self.touched = touched;
        changed
    }

    /// Auto Fill: the outline through `path` (canvas pixels, closed back to its start) filled into
    /// the stroke at full strength, as the stroke's colour; nothing with fewer than three places.
    /// Returns the pixels it changed.
    pub fn fill_path(&mut self, path: &[Vec2]) -> IRect {
        if path.len() < 3 || self.wet.is_some() || path.iter().any(|p| !(p.x.is_finite() && p.y.is_finite())) {
            return IRect::EMPTY;
        }
        let bounds = self.grid.area;
        let (lo, hi) =
            path.iter().fold((Vec2::new(f32::MAX, f32::MAX), Vec2::new(f32::MIN, f32::MIN)), |(lo, hi), p| {
                (Vec2::new(lo.x.min(p.x), lo.y.min(p.y)), Vec2::new(hi.x.max(p.x), hi.y.max(p.y)))
            });
        let area = IRect::new(lo.x.floor() as i32, lo.y.floor() as i32, hi.x.ceil() as i32 + 1, hi.y.ceil() as i32 + 1)
            .intersect(bounds);
        if area.is_empty() {
            return IRect::EMPTY;
        }
        let base = [self.colour.r, self.colour.g, self.colour.b];
        let mut changed = IRect::EMPTY;
        let width = (area.x1 - area.x0) as usize;
        let mut row = vec![0.0f32; width];
        for y in area.y0..area.y1 {
            row.fill(0.0);
            if !polygon_row(path, (area.x0, y), &mut row) {
                continue;
            }
            for (i, &c) in row.iter().enumerate() {
                if c <= 0.0 {
                    continue;
                }
                let x = area.x0 + i as i32;
                let t = TILE as i32;
                let Some(index) = self.grid.index(x.div_euclid(t), y.div_euclid(t)) else { continue };
                let at = (y.rem_euclid(t) * t + x.rem_euclid(t)) as usize;
                let Some(m) = self
                    .mask
                    .get_mut(index)
                    .map(|s| s.get_or_insert_with(|| vec![0.0; MASK_LEN].into_boxed_slice()))
                    .and_then(|t| t.get_mut(at))
                else {
                    continue;
                };
                let was = *m;
                let now = c + was * (1.0 - c);
                if now <= was {
                    continue;
                }
                *m = now;
                let colours = self.colours.as_mut().and_then(|t| t.get_mut(index));
                if let Some(px) = colours
                    .map(|s| s.get_or_insert_with(|| vec![base; MASK_LEN].into_boxed_slice()))
                    .and_then(|t| t.get_mut(at))
                {
                    let k = (now - was) / now.max(1e-6);
                    for (o, n) in px.iter_mut().zip(base) {
                        *o += (n - *o) * k;
                    }
                }
                changed = changed.union(IRect::new(x, y, x + 1, y + 1));
            }
        }
        self.touched = self.touched.union(changed);
        changed
    }

    /// Works `target` (the layer being painted) out again inside `rect` from the picture before
    /// the stroke and the masks (a wet stroke: from its own picture, held to the selection).
    pub fn apply(&mut self, target: &mut Raster, rect: IRect) {
        if let Some((work, _)) = self.wet.as_deref() {
            self.apply_wet(work, target, rect);
            return;
        }
        let tiles: Vec<(i32, i32)> = self.grid.tiles_in(rect).map(|(_, tx, ty)| (tx, ty)).collect();
        self.apply_tiles(target, tiles.into_iter());
    }

    /// As [`StrokePaint::apply`], only the tiles in `rect` whose coverage changed since they were
    /// last worked out (a big brush's stamps change their rims and leave the middles at their cap):
    /// the same pixels, fewer worked out. Tiles showing stamps laid for showing only (the reach
    /// ahead, see [`StrokePaint::show_instead`]) are left as they show until that is shown again
    /// or taken away, which works them out with the stroke's stamps since: worked out now they
    /// would lose it, and the reach would show cut away along the edges of the tiles the stroke
    /// went on into.
    pub fn apply_changed(&mut self, target: &mut Raster, rect: IRect) {
        if self.wet.is_some() {
            self.apply(target, rect);
            return;
        }
        let tiles: Vec<(i32, i32)> = self
            .grid
            .tiles_in(rect)
            .filter(|&(i, _, _)| self.changed_tiles.get(i).copied().unwrap_or(true) && !self.shown_tiles.contains(&i))
            .map(|(_, tx, ty)| (tx, ty))
            .collect();
        self.apply_tiles(target, tiles.into_iter());
    }

    /// What the last showing laid on `target` taken away (`shown`: the pixels it returned, worked
    /// out again where its tiles weren't kept).
    fn take_shown_away(&mut self, target: &mut Raster, shown: IRect) {
        let grid = self.grid;
        let was = std::mem::take(&mut self.shown_tiles);
        if !was.is_empty() {
            self.apply_tiles(target, was.into_iter().map(|i| grid.tile(i)));
        } else if !shown.is_empty() {
            self.apply(target, shown);
        }
    }

    /// Works out `tiles` of `target` from the picture before the stroke and its coverage (their
    /// coverage as worked out from then on).
    fn apply_tiles(&mut self, target: &mut Raster, tiles: impl Iterator<Item = (i32, i32)>) {
        self.note_past_edge(target);
        if let Some((work, _)) = self.wet.as_deref() {
            for (tx, ty) in tiles {
                self.apply_wet(work, target, crate::raster::tile_rect(tx, ty));
            }
            return;
        }
        // the tiles worked out pixel by pixel; the rest put back as they were before the stroke
        let mut work: Vec<(i32, i32, Option<std::sync::Arc<crate::raster::Tile>>)> = Vec::new();
        for (tx, ty) in tiles {
            let Some(index) = self.grid.index(tx, ty) else { continue };
            if let Some(c) = self.changed_tiles.get_mut(index) {
                *c = false;
            }
            if self.mask.get(index).and_then(Option::as_ref).is_none() {
                target.set_tile_at(tx, ty, self.before.tile_at(tx, ty));
                continue;
            }
            // the selection's coverage here (none: the stroke leaves this tile as it was)
            let clip = match &self.clip {
                Some(c) => match c.tile_at(tx, ty) {
                    Some(t) => Some(t),
                    None => {
                        target.set_tile_at(tx, ty, self.before.tile_at(tx, ty));
                        continue;
                    }
                },
                None => None,
            };
            // a locked transparency keeps a clear tile clear, as erasing does (no clear tile made
            // where an eraser passes past the page)
            if (self.keep_alpha || self.mode == PaintMode::Erase) && self.before.tile_at(tx, ty).is_none() {
                target.set_tile_at(tx, ty, None);
                continue;
            }
            work.push((tx, ty, clip));
        }
        // worked out in place; by several threads, each tile into a picture of its own put in after,
        // when there are enough of them
        if sharing(work.len(), work.len() >= SHARED_TILES) <= 1 {
            for (tx, ty, clip) in &work {
                if let Some(tile) = target.tile_mut_at(*tx, *ty) {
                    self.worked_out(*tx, *ty, clip.as_deref(), &mut tile.px);
                }
            }
            return;
        }
        let this = &*self;
        let made: Vec<Box<[u8]>> = shared_out(&work, SHARED_TILES, |(tx, ty, clip)| {
            let mut px = vec![0u8; crate::raster::TILE_BYTES].into_boxed_slice();
            this.worked_out(*tx, *ty, clip.as_deref(), &mut px);
            px
        });
        for ((tx, ty, _), px) in work.iter().zip(made) {
            if let Some(tile) = target.tile_mut_at(*tx, *ty) {
                tile.px.copy_from_slice(&px);
            }
        }
    }

    /// `target` told that the stroke has reached past its canvas's edge (pixels may then lie in its
    /// last tiles past it, where a reading of the canvas alone would leave them out).
    fn note_past_edge(&self, target: &mut Raster) {
        if !self.touched.is_empty() && self.touched.intersect(target.bounds()) != self.touched {
            target.note_past_edge();
        }
    }

    /// Tile (`tx`, `ty`) of the layer worked out into `out` (its pixels) from its picture before the
    /// stroke and its coverage, held to the selection's `clip` there.
    fn worked_out(&self, tx: i32, ty: i32, clip: Option<&crate::raster::Tile>, out: &mut [u8]) {
        let Some(index) = self.grid.index(tx, ty) else { return };
        let Some(mask) = self.mask.get(index).and_then(Option::as_ref) else { return };
        let stroke = [self.colour.r, self.colour.g, self.colour.b];
        let alpha = self.colour.a;
        let grain = self.look.grain.filter(|_| self.look.grain_per_stroke && self.look.depth > 0.0);
        let second = self.second.as_ref().map(|(m, _, mode)| (m.get(index).and_then(Option::as_ref), *mode));
        let colours = self.colours.as_ref().and_then(|c| c.get(index)).and_then(Option::as_ref);
        let before = self.before.tile_at(tx, ty);
        let px = out.as_chunks_mut::<4>().0.iter_mut();
        let was = before.as_ref().map(|t| t.px.as_chunks::<4>().0.iter());
        let mut was = was.into_iter().flatten();
        let (ox, oy) = ((tx * TILE as i32) as f32, (ty * TILE as i32) as f32);
        for (i, (out, m)) in px.zip(mask.iter()).enumerate() {
            let b = was.next().map_or([0.0; 4], p_f32);
            let mut cov = *m;
            if let Some((m2, mode)) = second {
                let m2 = m2.and_then(|t| t.get(i)).copied().unwrap_or(0.0);
                cov = blend::dual(mode, cov, m2);
            }
            if let Some(g) = grain
                && cov > 0.0
            {
                let (x, y) = (ox + (i as u32 % TILE) as f32 + 0.5, oy + (i as u32 / TILE) as f32 + 0.5);
                let gv = self.look.grain_at(g, x, y);
                cov = blend::grain(self.look.grain_blend, cov, gv, self.look.depth);
            }
            if let Some(c) = clip {
                let m = c.px.get(i * 4 + 3).map_or(0.0, |v| f32::from(*v) / 255.0);
                cov = cov.min(m);
            }
            let colour = colours.and_then(|c| c.get(i)).copied().unwrap_or(stroke);
            let v = self.composite(b, colour, alpha * cov * self.strength);
            for (o, v) in out.iter_mut().zip(v) {
                *o = (v * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    /// A wet stroke's picture `work` put into `target` inside `rect`: whole, or where a selection
    /// holds it, as far as the selection covers each pixel.
    fn apply_wet(&self, work: &Raster, target: &mut Raster, rect: IRect) {
        for (_, tx, ty) in self.grid.tiles_in(rect) {
            let painted = work.tile_at(tx, ty);
            let Some(clip) = &self.clip else {
                target.set_tile_at(tx, ty, painted);
                continue;
            };
            let Some(sel) = clip.tile_at(tx, ty) else {
                target.set_tile_at(tx, ty, self.before.tile_at(tx, ty));
                continue;
            };
            let before = self.before.tile_at(tx, ty);
            target.set_tile_at(tx, ty, painted.clone());
            let Some(out) = target.tile_mut_at(tx, ty) else { continue };
            for (i, px) in out.px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let m = sel.px.get(i * 4 + 3).map_or(0.0, |v| f32::from(*v) / 255.0);
                let b = before.as_ref().and_then(|t| t.px.get(i * 4..i * 4 + 4)).map_or([0u8; 4], |p| {
                    let mut q = [0u8; 4];
                    q.copy_from_slice(p);
                    q
                });
                for (o, w) in px.iter_mut().zip(b) {
                    let v = f32::from(w) + (f32::from(*o) - f32::from(w)) * m;
                    *o = v.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    /// The stroke's `colour` at alpha `sa` over (or behind, or erasing) the premultiplied `b`.
    fn composite(&self, b: [f32; 4], colour: [f32; 3], sa: f32) -> [f32; 4] {
        if sa <= 0.0 {
            return b;
        }
        if self.keep_alpha {
            return self.atop(b, colour, sa);
        }
        if self.mode == PaintMode::Erase {
            return b.map(|v| v * (1.0 - sa));
        }
        let [br, bg, bb, ba] = b;
        if self.behind {
            let k = sa * (1.0 - ba);
            return [br + colour[0] * k, bg + colour[1] * k, bb + colour[2] * k, ba + k];
        }
        // the colour the mode gives over what is there (where there is something)
        let under = if ba > 0.0 { [br / ba, bg / ba, bb / ba].map(|v| v.min(1.0)) } else { [0.0; 3] };
        let mut src = colour;
        if self.blend != BlendMode::Normal && ba > 0.0 {
            let mixed = blend::colour(self.blend, under, colour);
            for (s, m) in src.iter_mut().zip(mixed) {
                *s = (1.0 - ba) * *s + ba * m;
            }
        }
        let a = sa + ba * (1.0 - sa);
        if self.gamma && a > 0.0 {
            // mixed in linear light
            let mut rgb = [0.0; 3];
            for ((o, s), u) in rgb.iter_mut().zip(src).zip(under) {
                *o = gamma((linear(s) * sa + linear(u) * ba * (1.0 - sa)) / a) * a;
            }
            return [rgb[0], rgb[1], rgb[2], a];
        }
        [src[0] * sa + br * (1.0 - sa), src[1] * sa + bg * (1.0 - sa), src[2] * sa + bb * (1.0 - sa), a]
    }

    /// The stroke's `colour` at alpha `sa` on the premultiplied `b` whose transparency is locked:
    /// the picture is worked as if opaque and its alpha laid back on, so its alpha stays and its
    /// colour goes toward the stroke's (by the brush's blend mode, in linear light when the brush
    /// mixes so) as far as `sa`; behind an opaque picture nothing shows, so drawing behind leaves
    /// it as it was.
    fn atop(&self, b: [f32; 4], colour: [f32; 3], sa: f32) -> [f32; 4] {
        let [br, bg, bb, ba] = b;
        if ba <= 0.0 || self.behind {
            return b;
        }
        let under = [br / ba, bg / ba, bb / ba].map(|v| v.min(1.0));
        let src = if self.blend != BlendMode::Normal { blend::colour(self.blend, under, colour) } else { colour };
        let mut out = [0.0; 3];
        for ((o, s), u) in out.iter_mut().zip(src).zip(under) {
            let v = if self.gamma { gamma(linear(s) * sa + linear(u) * (1.0 - sa)) } else { u + (s - u) * sa };
            *o = v.clamp(0.0, 1.0) * ba;
        }
        [out[0], out[1], out[2], ba]
    }
}

/// A stamp made ready to lay: its look, the pixels it can reach, its colour, its turn (sine,
/// cosine), its grain, its shape drawn at its size, its cap and flow.
struct Ready {
    dab: Dab,
    look: Look,
    area: IRect,
    colour: [f32; 3],
    turn: (f32, f32),
    grain: Option<&'static BrushTexture>,
    cell: Option<std::sync::Arc<crate::brush::atlas::ShapeCell>>,
    /// A stamp read from a picture: how far along its turned axes it can lay anything (see
    /// [`Look::square_reach`]).
    square: Option<f32>,
    cap: f32,
    flow: f32,
    /// Its colour goes over the stroke's as far as it covers (see `StrokePaint::over`).
    over: bool,
}

impl Ready {
    /// The pixels of row `y` (`x0..x1`) the stamp can lay anything on: a stamp read from a picture
    /// lays nothing past its turned square (and the half pixel its drawing fades past it), however
    /// large the box round it that it is laid in; with a pixel to spare each side. Pixels past it
    /// are left as they would be (their coverage is none).
    fn span(&self, y: i32, x0: i32, x1: i32) -> (i32, i32) {
        let Some(reach) = self.square else { return (x0, x1) };
        let dab = &self.dab;
        let (sin, cos) = self.turn;
        let dy = y as f32 + 0.5 - dab.y;
        let aspect = dab.aspect.clamp(1e-3, 1.0);
        // |dx·cos + dy·sin| within the reach across, |−dx·sin + dy·cos| within it times the aspect
        // down (a little over, for rounding)
        let (mut lo, mut hi) = (f32::NEG_INFINITY, f32::INFINITY);
        for (a, b, limit) in [(cos, dy * sin, reach), (-sin, dy * cos, reach * aspect)] {
            let limit = limit * (1.0 + 1e-4) + 0.01;
            if a.abs() < 1e-6 {
                if b.abs() > limit {
                    return (x0, x0);
                }
                continue;
            }
            let (p, q) = ((-limit - b) / a, (limit - b) / a);
            lo = lo.max(p.min(q));
            hi = hi.min(p.max(q));
        }
        if lo.is_nan() || hi.is_nan() || lo > hi {
            return (x0, x0);
        }
        // pixel x's middle is x + 0.5: dx = x + 0.5 − the stamp's x
        let first = if lo.is_finite() { (dab.x + lo - 0.5).floor() as i32 - 1 } else { x0 };
        let last = if hi.is_finite() { (dab.x + hi - 0.5).ceil() as i32 + 2 } else { x1 };
        (first.clamp(x0, x1), last.clamp(x0, x1))
    }
}

/// One tile's share of a batch of stamps: its masks and colours (taken out of the stroke while they
/// are laid), the stamps reaching it in their order (indices into the batch's [`Ready`] stamps), and
/// the pixels they changed.
struct TileWork {
    index: usize,
    /// Its top left pixel.
    origin: (i32, i32),
    mask: Option<Box<[f32]>>,
    second: Option<Box<[f32]>>,
    colours: Option<Box<[[f32; 3]]>>,
    stamps: Vec<u32>,
    laid: IRect,
}

impl TileWork {
    fn new(index: usize, (tx, ty): (i32, i32), first: u32) -> TileWork {
        let t = TILE as i32;
        TileWork {
            index,
            origin: (tx.saturating_mul(t), ty.saturating_mul(t)),
            mask: None,
            second: None,
            colours: None,
            stamps: vec![first],
            laid: IRect::EMPTY,
        }
    }

    /// How many pixels its stamps reach in it.
    fn reach(&self, ready: &[Ready]) -> usize {
        let (ox, oy) = self.origin;
        let tile = IRect::new(ox, oy, ox + TILE as i32, oy + TILE as i32);
        let reach = |k: &u32| {
            ready.get(*k as usize).map_or(0, |r| {
                let part = r.area.intersect(tile);
                part.width() as usize * part.height() as usize
            })
        };
        self.stamps.iter().map(reach).sum()
    }
}

/// How far from its middle a shape picture draws anything, in units of its half side (as the
/// length of (u, v), each −1 … 1): its farthest drawn pixel and two more, as reading between
/// pixels can reach. Worked out once for each picture.
fn drawn_reach(picture: &'static BrushTexture) -> f32 {
    static KNOWN: std::sync::Mutex<Vec<(usize, f32)>> = std::sync::Mutex::new(Vec::new());
    let key = std::ptr::from_ref(picture) as usize;
    if let Ok(known) = KNOWN.lock()
        && let Some(&(_, reach)) = known.iter().find(|(k, _)| *k == key)
    {
        return reach;
    }
    let px = picture.pixels();
    let n = picture.side().max(1);
    let across = |k: usize| ((2 * k + 1) as f32 / n as f32 - 1.0).abs();
    let farthest = px
        .iter()
        .enumerate()
        .filter(|(_, v)| **v > 0)
        .map(|(k, _)| across(k % n).hypot(across(k / n)))
        .fold(0.0, f32::max);
    let reach = farthest + 4.0 / n as f32;
    if let Ok(mut known) = KNOWN.lock() {
        known.push((key, reach));
    }
    reach
}

/// A batch of stamps reaching this many pixels or more (each reached by one stamp counted once) is
/// laid by several threads, each taking whole tiles: below it, starting them costs more than they
/// save.
pub(crate) const SHARED_FROM: usize = 128 * 1024;
/// The most threads a batch is shared among.
const MOST_THREADS: usize = 8;

/// How many threads share `items` things to do, when there are `from` or more (and the device has
/// the cores): one otherwise.
pub(crate) fn sharing(items: usize, from: bool) -> usize {
    if !from || items < 2 {
        return 1;
    }
    std::thread::available_parallelism().map_or(1, std::num::NonZero::get).min(MOST_THREADS).min(items)
}

/// Runs `job(k)` for each `k` below `count` on `threads` threads (this one among them), each
/// taking the next `k` as it comes free (a phone's slower cores take fewer).
pub(crate) fn each_shared(count: usize, threads: usize, job: impl Fn(usize) + Sync) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        loop {
            let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if k >= count {
                break;
            }
            job(k);
        }
    };
    std::thread::scope(|scope| {
        let handles: Vec<_> = (1..threads).map(|_| scope.spawn(work)).collect();
        work();
        // (joined here: a thread that failed leaves what it held as it was)
        for h in handles {
            let _ = h.join();
        }
    });
}

/// Lays each tile's stamps (see [`TileWork`]), the tiles shared among threads when there are enough
/// pixels to make it worth starting them (never when `alone`); the tiles come back in their order.
fn lay_tiles(
    mut tiles: Vec<TileWork>,
    ready: &[Ready],
    before: &Raster,
    every_pixel: bool,
    alone: bool,
) -> Vec<TileWork> {
    let pixels: usize = tiles.iter().map(|t| t.reach(ready)).sum();
    let threads = sharing(tiles.len(), !alone && pixels >= SHARED_FROM);
    if threads <= 1 {
        for t in &mut tiles {
            lay_tile(t, ready, before, every_pixel);
        }
        return tiles;
    }
    let slots: Vec<std::sync::Mutex<&mut TileWork>> = tiles.iter_mut().map(std::sync::Mutex::new).collect();
    each_shared(slots.len(), threads, |k| {
        if let Some(Ok(mut t)) = slots.get(k).map(|s| s.lock()) {
            lay_tile(&mut t, ready, before, every_pixel);
        }
    });
    drop(slots);
    tiles
}

/// Lays `tile`'s stamps on its masks, in their order: each pixel takes a stamp's flow toward the
/// stamp's cap (pixels at the cap already, and those past a stamp's turned square, are left, unless
/// `every_pixel`), its colour where the stroke keeps colours (one laid behind, `before`, the
/// layer's picture before the stroke, over it).
fn lay_tile(tile: &mut TileWork, ready: &[Ready], before: &Raster, every_pixel: bool) {
    let (ox, oy) = tile.origin;
    let rect = IRect::new(ox, oy, ox + TILE as i32, oy + TILE as i32);
    for &k in &tile.stamps {
        let Some(r) = ready.get(k as usize) else { continue };
        let dab = &r.dab;
        let (look, (sin, cos), cap, flow, colour) = (r.look, r.turn, r.cap, r.flow, r.colour);
        let mask = if dab.second { tile.second.as_deref_mut() } else { tile.mask.as_deref_mut() };
        let Some(mask) = mask else { continue };
        let mut colours = if dab.second { None } else { tile.colours.as_deref_mut() };
        let part = r.area.intersect(rect);
        // (the pixels this stamp changes: a big brush's stamps mostly fall where the stroke is at
        // their cap already, which they leave as it is)
        let mut laid = IRect::EMPTY;
        for y in part.y0..part.y1 {
            let py = y as f32 + 0.5;
            let dy = py - dab.y;
            let row = ((y - oy) as u32 * TILE) as usize;
            let (x0, x1) = if every_pixel { (part.x0, part.x1) } else { r.span(y, part.x0, part.x1) };
            for x in x0..x1 {
                // at the cap already: nothing this stamp adds changes it (but a colour of its own
                // laid over the stroke's)
                if !every_pixel && !r.over && mask.get(row + (x - ox) as usize).is_some_and(|m| *m >= cap) {
                    continue;
                }
                let px = x as f32 + 0.5;
                let dx = px - dab.x;
                let mut c = look.coverage(dab, r.cell.as_deref(), cos, sin, dx, dy);
                if c <= 0.0 {
                    continue;
                }
                // faded across its turn, its grain bitten in, its edge bled
                c = dab.gradated(c, ((dx * cos + dy * sin) / dab.radius.max(1e-4) + 1.0) / 2.0);
                if let Some(g) = r.grain {
                    let (gx, gy) = look.stamp_grain_point(g, dab, (cos, sin), px, py);
                    let gv = look.grain_at(g, gx, gy);
                    c = blend::grain(look.grain_blend, c, gv, dab.grain_depth);
                }
                c = dab.bled(c);
                // laid over what the stroke has, held to the stamp's cap unless already past it
                let add = (c * flow).min(1.0);
                let i = row + (x - ox) as usize;
                let Some(m) = mask.get_mut(i) else { continue };
                let was = *m;
                let now = match look.build {
                    BuildUp::Capped => (add + was * (1.0 - add)).min(was.max(cap)),
                    BuildUp::Strongest => was.max(add.min(cap)),
                    BuildUp::Gradual => (was + add * (1.0 - was) * (1.0 - was)).min(was.max(cap)),
                };
                // (a stamp of its own colour over the stroke's lays it where it adds nothing)
                if add <= 0.0 || (now <= was && !r.over) {
                    continue;
                }
                *m = now.max(was);
                laid = laid.union(IRect::new(x, y, x + 1, y + 1));
                if let Some(cs) = colours.as_mut().and_then(|t| t.get_mut(i)) {
                    let k = if r.over { add.min(cap.max(was)) / m.max(1e-6) } else { (*m - was) / m.max(1e-6) };
                    let k = k.min(1.0);
                    let colour = dab.behind_colour(colour, before.pixel_at(x, y)).unwrap_or(colour);
                    for (o, n) in cs.iter_mut().zip(colour) {
                        *o += (n - *o) * k;
                    }
                }
            }
        }
        tile.laid = tile.laid.union(laid);
    }
}

/// A batch of stamps reaching this many pixels or more (over its tiles, a pixel counted for each
/// stamp reaching it) may be laid on the GPU when one is set (see [`set_stamper`] and [`Chooser`]),
/// unless [`set_gpu_from`] says otherwise: below it, sending it costs more than it saves.
pub const GPU_FROM: usize = 96 * 1024;

static GPU_FROM_NOW: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(GPU_FROM);

/// From how many pixels a batch goes to the GPU (a measurement's, or a test's: 0 sends every one).
pub fn set_gpu_from(pixels: usize) {
    GPU_FROM_NOW.store(pixels, std::sync::atomic::Ordering::Relaxed);
}

fn gpu_from() -> usize {
    GPU_FROM_NOW.load(std::sync::atomic::Ordering::Relaxed)
}

/// The time spent laying batches of stamps since the app started (nanoseconds), on the processor
/// and on the GPU (see [`stamps_time`]).
static STAMPS_CPU_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static STAMPS_GPU_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A batch of stamps laid in `took`, on the GPU or the processor.
fn stamps_took(gpu: bool, took: std::time::Duration) {
    let clock = if gpu { &STAMPS_GPU_NS } else { &STAMPS_CPU_NS };
    clock.fetch_add(u64::try_from(took.as_nanos()).unwrap_or(u64::MAX), std::sync::atomic::Ordering::Relaxed);
}

/// The time every stroke's batches of stamps have taken to lay since the app started, on the
/// processor and on the GPU (a batch the GPU refused, the processor's): a stroke's share is the
/// difference over it (for the log).
pub fn stamps_time() -> (std::time::Duration, std::time::Duration) {
    let read = |clock: &std::sync::atomic::AtomicU64| {
        std::time::Duration::from_nanos(clock.load(std::sync::atomic::Ordering::Relaxed))
    };
    (read(&STAMPS_CPU_NS), read(&STAMPS_GPU_NS))
}

/// The words a stamp takes in a [`StampJob`] (each a `u32`; numbers as their bits): its middle,
/// radius, aspect, turn (cosine, sine), flow and cap; its gradation, bleed (low, high), grain depth
/// and movement; its round's edge; the pixels it can reach (x0, y0, x1, y1); how its shape is read
/// (0 the exact round, 1 its drawn cell, 2 the shape's picture filtered, 3 the picture read hard),
/// its cell's place in [`StampJob::cells`] and size, its hard size, the share a stamp under a pixel
/// keeps, and whether its grain bites.
pub const STAMP_WORDS: usize = 24;

/// A batch of stamps for the GPU to lay on its tiles' masks, the steps the processor takes (see
/// [`lay_tile`]): each pixel of each tile takes the stamps reaching the tile in their order.
pub struct StampJob {
    /// The brush's look: its flags (bit 0 inverted, 1 flipped across, 2 flipped down, 3
    /// anti-aliased, 4 grain inverted), the grain's side, its side on the canvas and its tile (the
    /// two as bits), the grain's brightness and contrast (bits), how it bites (see
    /// [`grain_mode_index`]) and the shape picture's side.
    pub look: [u32; 8],
    /// [`STAMP_WORDS`] a stamp.
    pub stamps: Vec<u32>,
    /// Each tile's top left pixel.
    pub origins: Vec<[i32; 2]>,
    /// Each tile's stamps: where they start in `order` and how many.
    pub lists: Vec<[u32; 2]>,
    pub order: Vec<u32>,
    /// Each tile's mask ([`TILE`] × [`TILE`], row by row): what it holds before, laid on in place.
    pub masks: Vec<f32>,
    /// The shape's picture (the stamps reading it), the grain's, and the stamps' cells' bordered
    /// squares one after another.
    pub picture: &'static [u8],
    pub grain: &'static [u8],
    pub cells: Vec<u8>,
    /// Set by the stamper when the batch's time holds a cost paid once (the brush's pictures sent,
    /// its buffers made): the batch is left out of what the stroke learns of the GPU's time.
    pub warming: bool,
}

/// What lays a [`StampJob`] in place of the processor; false when it couldn't.
pub type Stamper = dyn Fn(&mut StampJob) -> bool + Send + Sync;

static STAMPER: std::sync::RwLock<Option<std::sync::Arc<Stamper>>> = std::sync::RwLock::new(None);

/// Sets (or, with none, takes away) what lays large batches of stamps instead of the processor.
pub fn set_stamper(s: Option<std::sync::Arc<Stamper>>) {
    *STAMPER.write().unwrap_or_else(std::sync::PoisonError::into_inner) = s;
}

fn stamper() -> Option<std::sync::Arc<Stamper>> {
    STAMPER.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

/// How a grain bites, as a [`StampJob`] names it: 1 Multiply, 2 Subtract, 3 Darken, 4 Overlay, 5
/// Color Dodge, 6 Color Burn, 7 Linear Burn, 8 Hard Mix, 9 Linear Height, 10 Height; 0 not at all.
pub fn grain_mode_index(mode: BlendMode) -> u32 {
    match mode {
        BlendMode::Multiply => 1,
        BlendMode::Subtract => 2,
        BlendMode::Darken => 3,
        BlendMode::Overlay => 4,
        BlendMode::ColorDodge => 5,
        BlendMode::ColorBurn => 6,
        BlendMode::LinearBurn => 7,
        BlendMode::HardMix => 8,
        BlendMode::LinearHeight => 9,
        BlendMode::Height => 10,
        _ => 0,
    }
}

/// Where a brush's large batches of stamps are laid: on the GPU only when it is found clearly the
/// quicker for the brush at that size. Each side's time for a pixel of the work (what the batch's
/// stamps reach, over its tiles) is measured as it goes; a batch goes to the GPU when its time there
/// is under [`GPU_MARGIN`] of the processor's. Each side is tried once first (the GPU, then the
/// processor). While the GPU is the quicker, the processor is tried again [`CONFIRM`] batches on
/// (its first batch of a stroke may have been laid before its clock came up), then twice as far
/// each time it is still the slower (up to [`RECHECK_MOST`]). While the processor is, the GPU is
/// tried again only [`GPU_RECHECK`] batches on, then [`RECHECK_MOST`]: each try costs what sending
/// any batch there costs, more than a light brush's whole batch, so a brush the GPU doesn't clearly
/// speed up pays about one try a size. A side tried again takes the time it takes then (what it
/// had is old). A batch whose GPU time holds a cost paid once (the brush's pictures sent, buffers
/// made) is left out. What a brush's strokes learnt is kept for its next strokes, by the brush and
/// its stamps' size (doublings). Which is quicker depends on the brush and the device: a soft,
/// grained brush whose stamps add up below their cap is far quicker on the GPU, an opaque one the
/// processor lays about as quickly as it is sent there.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Chooser {
    /// Seconds a pixel of work on the GPU and on the processor (averages).
    gpu: Option<f64>,
    cpu: Option<f64>,
    /// Batches since the slower side was last tried, and how many to wait before trying it again.
    since: u32,
    wait: u32,
}

impl Default for Chooser {
    fn default() -> Chooser {
        Chooser { gpu: None, cpu: None, since: 0, wait: CONFIRM }
    }
}

/// The GPU takes a batch only when its time there is under this share of the processor's.
const GPU_MARGIN: f64 = 0.7;
/// The processor, found the slower, is tried again this many batches on (then twice as far each
/// time, up to [`RECHECK_MOST`]); the GPU, found the slower, this many on and then the most.
const CONFIRM: u32 = 4;
const GPU_RECHECK: u32 = 512;
const RECHECK_MOST: u32 = 1024;

impl Chooser {
    /// Whether the GPU is found the quicker, by the margin.
    fn gpu_quicker(&self) -> bool {
        match (self.gpu, self.cpu) {
            (Some(g), Some(c)) => g < GPU_MARGIN * c,
            _ => false,
        }
    }

    /// Where the next batch goes, and whether it tries the side found slower.
    fn pick(&self) -> (bool, bool) {
        match (self.gpu, self.cpu) {
            (None, _) => (true, false),
            (_, None) => (false, false),
            _ => {
                let probe = self.since >= self.wait;
                (self.gpu_quicker() != probe, probe)
            }
        }
    }

    /// A batch of `work` laid on the GPU (`gpu`) or the processor in `took` seconds; `probe`: it
    /// tried the side found slower.
    fn tell(&mut self, gpu: bool, probe: bool, work: f64, took: f64) {
        if !(work > 0.0 && took.is_finite() && took >= 0.0) {
            return;
        }
        let rate = took / work;
        let first_pair = self.gpu.is_none() || self.cpu.is_none();
        let side = if gpu { &mut self.gpu } else { &mut self.cpu };
        *side = Some(match *side {
            Some(r) if !probe => 0.7 * r + 0.3 * rate,
            _ => rate,
        });
        let both = self.gpu.is_some() && self.cpu.is_some();
        if both && (first_pair || probe) {
            // the side found slower now: the processor tried again soon, then further off each time
            // it is still the slower; the GPU much later
            self.wait = match (self.gpu_quicker(), first_pair || gpu) {
                (true, true) => CONFIRM,
                (true, false) => self.wait.saturating_mul(2).min(RECHECK_MOST),
                (false, true) if !first_pair => self.wait.saturating_mul(2).clamp(GPU_RECHECK, RECHECK_MOST),
                (false, _) => GPU_RECHECK,
            };
            self.since = 0;
        } else {
            self.since = self.since.saturating_add(1);
        }
    }
}

/// What each brush's strokes learnt (see [`Chooser`]), by its id and its stamps' size (doublings),
/// the latest last; the oldest let go of past [`LEARNT_MOST`].
type Learnt = Vec<((String, i32), Chooser)>;
static LEARNT: std::sync::Mutex<Learnt> = std::sync::Mutex::new(Vec::new());
const LEARNT_MOST: usize = 64;

fn learnt(key: &(String, i32)) -> Chooser {
    let l = LEARNT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    l.iter().rev().find(|(k, _)| k == key).map(|(_, c)| *c).unwrap_or_default()
}

fn learn(key: (String, i32), c: Chooser) {
    let mut l = LEARNT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    l.retain(|(k, _)| *k != key);
    l.push((key, c));
    if l.len() > LEARNT_MOST {
        l.remove(0);
    }
}

/// How much of what `tiles`' stamps reach (pixels over the tiles) can still change, a pixel under
/// the cap of a stamp reaching it: what a batch's work is counted in. Each mask is sampled, every
/// [`WORK_SAMPLE`]th pixel (its share under the cap; which tiles go to the GPU is worked out whole,
/// see [`open_tiles`]).
fn open_work(tiles: &[TileWork], ready: &[Ready]) -> f64 {
    let mut work = 0.0f64;
    for t in tiles {
        let cap = t.stamps.iter().filter_map(|k| ready.get(*k as usize)).map(|r| r.cap).fold(0.0, f32::max);
        let share = t.mask.as_deref().map_or(1.0, |m| {
            let (n, under) =
                m.iter().step_by(WORK_SAMPLE).fold((0usize, 0usize), |(n, u), v| (n + 1, u + usize::from(*v < cap)));
            under as f64 / n.max(1) as f64
        });
        work += t.reach(ready) as f64 * share;
    }
    work
}

/// [`open_work`] reads every this many pixels of a mask (not a divisor of a tile's side: the samples
/// fall in every column).
const WORK_SAMPLE: usize = 13;

/// Which of `tiles` can still change: a pixel under the cap of a stamp reaching it (the GPU is sent
/// only those; worked out on its time).
fn open_tiles(tiles: &[TileWork], ready: &[Ready]) -> Vec<bool> {
    tiles
        .iter()
        .map(|t| {
            let cap = t.stamps.iter().filter_map(|k| ready.get(*k as usize)).map(|r| r.cap).fold(0.0, f32::max);
            t.mask.as_deref().is_none_or(|m| m.iter().any(|v| *v < cap))
        })
        .collect()
}

/// Lays `tiles`' stamps on the GPU through `stamper` (see [`StampJob`]), only the tiles `sent`
/// says can still change (pixels at their stamps' cap already, which the processor passes over at
/// once, are neither sent nor read back: an opaque brush's stroke is mostly at its cap behind its
/// newest stamps); the tiles back as they came when it couldn't, for the processor. With them,
/// whether the GPU's time held a cost paid once ([`StampJob::warming`]).
fn lay_on_gpu(
    mut tiles: Vec<TileWork>,
    ready: &[Ready],
    look: &Look,
    stamper: &Stamper,
    sent: &[bool],
) -> Result<(Vec<TileWork>, bool), Vec<TileWork>> {
    const LEN: usize = (TILE * TILE) as usize;
    let mut job = StampJob {
        look: [
            u32::from(look.inverted)
                | u32::from(look.flip_x) << 1
                | u32::from(look.flip_y) << 2
                | u32::from(look.anti_aliasing) << 3
                | u32::from(look.grain_inverted) << 4,
            look.grain.map_or(1, |g| g.side() as u32),
            look.grain_tile.to_bits(),
            look.grain.map_or(1.0, |g| g.tile() as f32).to_bits(),
            look.brightness.to_bits(),
            look.contrast.to_bits(),
            grain_mode_index(look.grain_blend),
            look.shape.map_or(1, |s| s.side() as u32),
        ],
        stamps: Vec::with_capacity(ready.len() * STAMP_WORDS),
        origins: Vec::with_capacity(tiles.len()),
        lists: Vec::with_capacity(tiles.len()),
        order: Vec::new(),
        masks: Vec::with_capacity(tiles.len() * LEN),
        picture: look.shape.map_or(&[][..], |s| s.pixels()),
        grain: look.grain.map_or(&[][..], |g| g.pixels()),
        cells: Vec::new(),
        warming: false,
    };
    // each cell once
    let mut cells: Vec<(usize, u32)> = Vec::new();
    for r in ready {
        let d = &r.dab;
        let cell = r.cell.as_deref();
        let (kind, small) = match (look.shape, cell) {
            (None, Some(_)) => (1, 1.0),
            (None, None) => (0, 1.0),
            (Some(_), _) => {
                let small = if d.radius < 0.5 { (d.radius * 2.0).powi(2) } else { 1.0 };
                let kind = if !look.anti_aliasing {
                    3
                } else if cell.is_some() {
                    1
                } else {
                    2
                };
                (kind, small)
            }
        };
        let (mut cell_at, mut cell_n) = (0u32, 0u32);
        if let (1, Some(c)) = (kind, cell) {
            let key = std::ptr::from_ref(c) as usize;
            cell_at = match cells.iter().find(|(k, _)| *k == key) {
                Some((_, at)) => *at,
                None => {
                    let at = job.cells.len() as u32;
                    job.cells.extend_from_slice(c.bordered());
                    cells.push((key, at));
                    at
                }
            };
            cell_n = c.size() as u32;
        }
        let (sin, cos) = r.turn;
        let f = f32::to_bits;
        job.stamps.extend_from_slice(&[
            f(d.x),
            f(d.y),
            f(d.radius),
            f(d.aspect),
            f(cos),
            f(sin),
            f(r.flow),
            f(r.cap),
            f(d.gradation),
            f(d.bleed.0),
            f(d.bleed.1),
            f(d.grain_depth),
            f(d.grain_movement),
            f(look.round_edge(d.radius)),
            r.area.x0 as u32,
            r.area.y0 as u32,
            r.area.x1 as u32,
            r.area.y1 as u32,
            kind,
            cell_at,
            cell_n,
            crate::brush::atlas::whole_size(d.radius * 2.0) as u32,
            f(small),
            u32::from(r.grain.is_some()),
        ]);
    }
    for (t, _) in tiles.iter().zip(sent).filter(|(_, s)| **s) {
        let Some(mask) = t.mask.as_deref() else { return Err(tiles) };
        job.origins.push([t.origin.0, t.origin.1]);
        job.lists.push([job.order.len() as u32, t.stamps.len() as u32]);
        job.order.extend_from_slice(&t.stamps);
        job.masks.extend_from_slice(mask);
    }
    if !stamper(&mut job) || job.masks.len() != job.origins.len() * LEN {
        return Err(tiles);
    }
    // each tile's mask as laid, and the pixels it changed (those not sent are as they were)
    let laid_tiles = tiles.iter_mut().zip(sent).filter(|(_, s)| **s).map(|(t, _)| t);
    for (t, laid) in laid_tiles.zip(job.masks.as_chunks::<LEN>().0) {
        let Some(mask) = t.mask.as_deref_mut() else { continue };
        let (ox, oy) = t.origin;
        for (i, (m, now)) in mask.iter_mut().zip(laid).enumerate() {
            if *now > *m {
                let (x, y) = (ox + (i as u32 % TILE) as i32, oy + (i as u32 / TILE) as i32);
                t.laid = t.laid.union(IRect::new(x, y, x + 1, y + 1));
            }
            *m = *now;
        }
    }
    Ok((tiles, job.warming))
}

/// Tiles worked out onto the layer by several threads from this many on (each tile's pixels its own).
const SHARED_TILES: usize = 12;

/// `make` of each of `items`, in their order: by several threads, each taking the next item as it
/// comes free, when there are `from` items or more (and the device has the cores).
fn shared_out<I: Sync, T: Send>(items: &[I], from: usize, make: impl Fn(&I) -> T + Sync) -> Vec<T> {
    let threads = sharing(items.len(), items.len() >= from);
    if threads <= 1 {
        return items.iter().map(&make).collect();
    }
    let slots: Vec<std::sync::Mutex<Option<T>>> = items.iter().map(|_| std::sync::Mutex::new(None)).collect();
    each_shared(items.len(), threads, |k| {
        if let (Some(i), Some(Ok(mut slot))) = (items.get(k), slots.get(k).map(|s| s.lock())) {
            *slot = Some(make(i));
        }
    });
    // (an item a failed thread held: made here)
    items.iter().zip(slots).map(|(i, slot)| slot.into_inner().ok().flatten().unwrap_or_else(|| make(i))).collect()
}

/// The closed outline through `path` (non-zero winding) laid on one row of pixels: `row` takes, for
/// each pixel from (`x0`, `y`), how much of it the outline covers (four by four points in each).
/// Whether it covered any.
fn polygon_row(path: &[Vec2], (x0, y): (i32, i32), row: &mut [f32]) -> bool {
    const N: usize = 4;
    let share = 1.0 / (N * N) as f32;
    let mut any = false;
    let mut crossings: Vec<(f32, i32)> = Vec::new();
    for j in 0..N {
        let sy = y as f32 + (j as f32 + 0.5) / N as f32;
        crossings.clear();
        for (k, a) in path.iter().enumerate() {
            let b = path.get(k + 1).or(path.first()).copied().unwrap_or(*a);
            let up = a.y <= sy && b.y > sy;
            let down = b.y <= sy && a.y > sy;
            if up || down {
                let x = a.x + (sy - a.y) / (b.y - a.y) * (b.x - a.x);
                crossings.push((x, if up { 1 } else { -1 }));
            }
        }
        crossings.sort_by(|p, q| p.0.total_cmp(&q.0));
        let mut wind = 0;
        let mut from = 0.0;
        for &(x, dir) in &crossings {
            let was = wind;
            wind += dir;
            if was == 0 && wind != 0 {
                from = x;
            } else if was != 0 && wind == 0 {
                // the samples x0 + i + (s + 0.5) / N inside from … x
                let first = ((from - x0 as f32) * N as f32 - 0.5).ceil().max(0.0) as usize;
                let last = ((x - x0 as f32) * N as f32 - 0.5).ceil().max(0.0) as usize;
                for s in first..last.min(row.len() * N) {
                    if let Some(c) = row.get_mut(s / N) {
                        *c += share;
                        any = true;
                    }
                }
            }
        }
    }
    any
}

fn linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn gamma(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

fn p_f32(p: &[u8; 4]) -> [f32; 4] {
    p.map(|v| f32::from(v) / 255.0)
}

#[cfg(test)]
mod fall_off_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn dab(x: f32, y: f32, radius: f32) -> Dab {
        Dab::round(x, y, radius)
    }

    /// A big brush's stamps leave the pixels the stroke has at their cap alone and work out only
    /// where they add, and only the tiles they changed are worked out on the layer: the same
    /// picture as when every stamp works out every pixel it reaches and every tile it touches, at
    /// full and part flow and opacity; and its reach ahead shown, then shown again further on in
    /// one pass, leaves the layer as the stroke and the new reach alone make it.
    #[test]
    fn stamps_leave_what_is_at_their_cap_and_paint_the_same() {
        for (flow, opacity) in [(1.0, 1.0), (0.3, 1.0), (1.0, 0.6), (0.5, 0.5)] {
            let brush = BrushSettings::new_brush();
            let colour = Rgba::from_rgb_hex(0x3080F0);
            let mut quick = StrokePaint::new(&Raster::new(1400, 800), colour, 0.8, &brush, PaintMode::Paint);
            let mut slow = quick.clone().working_out_every_pixel();
            let (mut a, mut b) = (Raster::new(1400, 800), Raster::new(1400, 800));
            let mut shown = IRect::EMPTY;
            let stamp = |t: f32| Dab { flow, opacity, ..dab(250.0 + 10.0 * t, 300.0 + 2.5 * t, 125.0) };
            // stamps 250 across, 25 apart (a tenth of their size), three a pen event, the reach
            // ahead (two stamps on) shown again each event over the last
            for k in 0..30 {
                let dabs: Vec<Dab> = (0..3).map(|j| stamp((k * 3 + j) as f32)).collect();
                let r = quick.add_dabs(&dabs);
                quick.apply_changed(&mut a, r);
                let ahead = [stamp((k * 3 + 4) as f32), stamp((k * 3 + 5) as f32)];
                shown = quick.show_instead(&ahead, &mut a, shown);
                let all = slow.add_dabs(&dabs);
                slow.apply(&mut b, all);
            }
            // the reach as it shows now, laid on the stroke for showing alone
            let mut c = b.clone();
            let mut with = slow.clone();
            let last = [stamp(91.0), stamp(92.0)];
            let r = with.add_dabs(&last);
            with.apply(&mut c, r);
            assert_eq!(a.read_rect(a.bounds()), c.read_rect(c.bounds()), "flow {flow}, opacity {opacity}");
            // taken away: the stroke alone
            quick.apply(&mut a, shown);
            assert_eq!(a.read_rect(a.bounds()), b.read_rect(b.bounds()), "flow {flow}, opacity {opacity}");
        }
    }

    /// A large batch of a smooth brush's stamps is handed to the stamper with every tile it reaches
    /// (its mask as it was) and every stamp; one the stamper refuses is laid by the processor, the
    /// layer the same to the byte. A hard-edged brush's, a dual brush's and a small batch never go.
    /// One the GPU warmed up on isn't timed.
    #[test]
    fn a_large_batch_goes_to_the_stamper_and_one_it_refuses_is_laid_here_the_same() {
        use std::sync::{Arc, Mutex};
        // (the batches laid on this test's thread: other tests lay theirs meanwhile, refused too, so
        // they come out as they would)
        let me = std::thread::current().id();
        let seen: Arc<Mutex<Vec<(usize, usize, usize)>>> = Arc::default();
        let s = Arc::clone(&seen);
        set_stamper(Some(Arc::new(move |job: &mut StampJob| {
            if let (true, Ok(mut s)) = (std::thread::current().id() == me, s.lock()) {
                s.push((job.origins.len(), job.stamps.len() / STAMP_WORDS, job.masks.len()));
            }
            false
        })));
        let lay = |brush: &BrushSettings, dabs: &[Dab]| {
            let mut paint = StrokePaint::new(&Raster::new(1200, 800), Rgba::BLACK, 1.0, brush, PaintMode::Paint);
            let mut layer = Raster::new(1200, 800);
            for d in dabs.chunks(3) {
                let r = paint.add_dabs(d);
                paint.apply_changed(&mut layer, r);
            }
            layer
        };
        let big: Vec<Dab> = (0..6).map(|k| dab(300.0 + 40.0 * k as f32, 400.0, 200.0)).collect();
        let smooth = BrushSettings::new_brush();
        let handed = lay(&smooth, &big);
        set_stamper(None);
        let here = lay(&smooth, &big);
        assert_eq!(handed.read_rect(handed.bounds()), here.read_rect(here.bounds()));
        let got = seen.lock().map(|s| s.clone()).unwrap_or_default();
        // two batches of three 400 px stamps: the first's some 7 × 9 tiles, the second's those not
        // at their cap already (the first's covered whole are left out), every mask whole
        assert!(got.len() >= 2 && got[0].0 >= 36 && got[1].0 < got[0].0, "{got:?}");
        assert!(got.iter().all(|&(tiles, stamps, masks)| stamps == 3 && tiles >= 1 && masks == tiles * MASK_LEN));
        // a hard-edged brush, a dual brush and small stamps aren't handed over
        let s = Arc::clone(&seen);
        set_stamper(Some(Arc::new(move |job: &mut StampJob| {
            if let (true, Ok(mut s)) = (std::thread::current().id() == me, s.lock()) {
                s.push((job.origins.len(), 0, 0));
            }
            false
        })));
        let before = seen.lock().map(|s| s.len()).unwrap_or_default();
        let hard = BrushSettings { anti_aliasing: false, ..BrushSettings::new_brush() };
        let dual = BrushSettings { dual: Some(Box::new(BrushSettings::new_brush())), ..BrushSettings::new_brush() };
        let small: Vec<Dab> = (0..6).map(|k| dab(300.0 + 4.0 * k as f32, 400.0, 20.0)).collect();
        let _ = (lay(&hard, &big), lay(&dual, &big), lay(&smooth, &small));
        // nor a brush engine's stroke: its own tips, a build of its own, its stamps flipped
        let tip = textures::import("test.gpu.tip", "Tip", TextureKind::Shape, 16, vec![255; 256]).unwrap();
        let tips: &'static [&'static BrushTexture] = Box::leak(vec![tip].into_boxed_slice());
        let engine = |change: &dyn Fn(StrokePaint) -> StrokePaint, dabs: &[Dab]| {
            let paint = StrokePaint::new(&Raster::new(1200, 800), Rgba::BLACK, 1.0, &smooth, PaintMode::Paint);
            let (mut paint, mut layer) = (change(paint), Raster::new(1200, 800));
            for d in dabs.chunks(3) {
                let r = paint.add_dabs(d);
                paint.apply_changed(&mut layer, r);
            }
        };
        let flipped: Vec<Dab> = big.iter().map(|d| Dab { flip: [true, false], ..*d }).collect();
        engine(&|p| p.with_tips(tips, &[]), &big);
        engine(&|p| p.building(BuildUp::Gradual, BuildUp::Capped), &big);
        engine(&|p| p, &flipped);
        set_stamper(None);
        assert_eq!(seen.lock().map(|s| s.len()).unwrap_or_default(), before);
        // batches the GPU warmed up on (laid, its time holding the pictures' sending) aren't
        // timed: each next batch tries the GPU again, and nothing is kept for the brush
        let s = Arc::clone(&seen);
        set_stamper(Some(Arc::new(move |job: &mut StampJob| {
            let mine = std::thread::current().id() == me;
            if let (true, Ok(mut s)) = (mine, s.lock()) {
                s.push((job.origins.len(), 0, 0));
                job.warming = true;
            }
            mine
        })));
        let before = seen.lock().map(|s| s.len()).unwrap_or_default();
        let warmed = BrushSettings { id: "tooncraft.test.warming".to_owned(), ..BrushSettings::new_brush() };
        let _ = lay(&warmed, &big);
        set_stamper(None);
        assert_eq!(seen.lock().map(|s| s.len()).unwrap_or_default(), before + 2);
        assert!((0..16).all(|size| learnt(&(warmed.id.clone(), size)) == Chooser::default()));
    }

    /// A brush's large batches go to the GPU only where it is clearly the quicker: each side tried
    /// once, then the GPU only when its time is under the margin of the processor's (a GPU only a
    /// quarter quicker left alone); the GPU, found the slower, tried again 512 batches on, then 1024
    /// (a brush it doesn't speed up loses a GPU batch's time every 500 to 1000 batches: under 0.1 %
    /// a little slower, under 1 % five times slower); the processor, found the slower, 4, 8, 16… on;
    /// and what was learnt is kept for the brush's next strokes.
    #[test]
    fn large_batches_go_to_the_gpu_only_where_it_is_clearly_the_quicker() {
        // a batch holds 100 000 pixels of work
        let run = |c: &mut Chooser, gpu_ms: f64, cpu_ms: f64, n: usize| -> Vec<bool> {
            (0..n)
                .map(|_| {
                    let (gpu, probe) = c.pick();
                    c.tell(gpu, probe, 100_000.0, if gpu { gpu_ms } else { cpu_ms } / 1000.0);
                    gpu
                })
                .collect()
        };
        // the GPU five times the slower (an opaque brush, large): the GPU first, the processor
        // next, then the processor alone, the GPU not tried again for 512 batches
        let mut c = Chooser::default();
        let sides = run(&mut c, 20.0, 4.0, 400);
        assert_eq!(&sides[..2], &[true, false]);
        assert_eq!(sides.iter().filter(|g| **g).count(), 1, "{sides:?}");
        // what that cost against the processor alone: its first try, 1 % of 400 batches
        let spent: f64 = sides.iter().map(|g| if *g { 20.0 } else { 4.0 }).sum();
        assert!(spent <= 400.0 * 4.0 * 1.01, "{spent}");
        // and once tried again, still the slower: then 1024 batches on
        let sides = run(&mut c, 20.0, 4.0, 1600);
        let spent: f64 = sides.iter().map(|g| if *g { 20.0 } else { 4.0 }).sum();
        assert!(spent <= 1600.0 * 4.0 * 1.01, "{spent}");
        let tried: Vec<usize> = sides.iter().enumerate().filter(|(_, g)| **g).map(|(i, _)| i).collect();
        assert_eq!(tried.len(), 2, "{tried:?}");
        assert!(tried[1] - tried[0] > 1000, "{tried:?}");
        // a GPU only a quarter quicker (under the margin: what it saves a batch can be lost on the
        // rest of the stroke): the processor's, the GPU tried again 512 batches on
        let mut c = Chooser::default();
        let sides = run(&mut c, 3.0, 4.0, 600);
        let tried: Vec<usize> = sides.iter().enumerate().filter(|(_, g)| **g).map(|(i, _)| i).collect();
        assert_eq!(tried, [0, 514]);
        // a GPU a tenth slower (a light brush, where sending a batch costs as much as laying it):
        // the processor's, under 0.1 % lost over a thousand batches
        let mut c = Chooser::default();
        let sides = run(&mut c, 4.4, 4.0, 1000);
        let spent: f64 = sides.iter().map(|g| if *g { 4.4 } else { 4.0 }).sum();
        assert!(spent <= 1000.0 * 4.0 * 1.001, "{spent}");
        // a GPU twice as quick (a soft, grained brush): it takes the batches, the processor tried
        // again 4, 8, 16… batches on
        let mut c = Chooser::default();
        let sides = run(&mut c, 2.0, 4.0, 400);
        let tried: Vec<usize> = sides.iter().enumerate().filter(|(_, g)| !**g).map(|(i, _)| i).collect();
        assert_eq!(tried, [1, 6, 15, 32, 65, 130, 259]);
        // the processor's first batch slow (its clock not yet up) and the GPU a tenth slower: the
        // GPU takes four batches, till the processor, tried again, is found the quicker; then the
        // processor keeps them, the GPU not tried again for 512
        let mut c = Chooser::default();
        let mut sides = Vec::new();
        for i in 0..400 {
            let (gpu, probe) = c.pick();
            let cpu_ms = if i == 1 { 12.0 } else { 4.0 };
            c.tell(gpu, probe, 100_000.0, if gpu { 4.4 } else { cpu_ms } / 1000.0);
            sides.push(gpu);
        }
        let tried: Vec<usize> = sides.iter().enumerate().filter(|(_, g)| **g).map(|(i, _)| i).collect();
        assert_eq!(tried, [0, 2, 3, 4, 5]);
        // kept for the brush's next stroke at that size, apart from its other sizes and brushes
        let key = ("tooncraft.test.chooser".to_owned(), 8);
        learn(key.clone(), c);
        assert_eq!(learnt(&key), c);
        assert_eq!(learnt(&(key.0.clone(), 7)), Chooser::default());
        assert_eq!(learnt(&("tooncraft.test.other".to_owned(), 8)), Chooser::default());
        // nothing measured: nothing learnt
        let before = c;
        c.tell(true, false, 0.0, 1.0);
        c.tell(false, false, 10.0, f64::NAN);
        assert_eq!(c, before);
    }

    /// Big stamps laid by several threads, each taking whole tiles, each row only as far as the
    /// stamp's turned square reaches, come out exactly as one thread working out every pixel of
    /// every stamp's box lays them: a textured brush with a grain, colour jitter and a second brush,
    /// its stamps 260 across a few pixels apart and turning, several to a call, with its reach ahead
    /// shown; the layer the same to the byte. (Squashed by tilt too.)
    #[test]
    fn stamps_shared_among_threads_lay_what_one_thread_lays() {
        let second = BrushSettings { shape: textures::WAX_BLOB.into(), ..BrushSettings::new_brush() };
        let textured = BrushSettings {
            shape: textures::CHALK_SCRUB.into(),
            grain: textures::SKETCH_PAPER.into(),
            hue_jitter: 1.0,
            dual: Some(Box::new(second)),
            ..BrushSettings::new_brush()
        };
        let inverted =
            BrushSettings { shape: textures::DRY_SCRUB.into(), shape_inverted: true, ..BrushSettings::new_brush() };
        let hard =
            BrushSettings { shape: textures::WAX_STICK.into(), anti_aliasing: false, ..BrushSettings::new_brush() };
        // the smooth round, read from its drawn picture under 32 pixels across
        let round = BrushSettings::new_brush();
        let colour = Rgba::from_rgb_hex(0x3080F0);
        let mut before = Raster::new(900, 600);
        let mut under = StrokePaint::round(&before, Rgba::from_rgb_hex(0x20A040), 1.0, PaintMode::Paint);
        let r = under.add_dabs(&[dab(400.0, 300.0, 120.0)]);
        under.apply(&mut before, r);
        for (name, brush, radius) in [
            ("textured", &textured, 130.0),
            ("textured small", &textured, 7.3),
            ("inverted", &inverted, 90.0),
            ("hard", &hard, 60.0),
            ("round small", &round, 11.6),
        ] {
            let mut shared = StrokePaint::new(&before, colour, 0.9, brush, PaintMode::Paint);
            let mut alone = shared.clone().laying_alone().working_out_every_pixel();
            let (mut a, mut b) = (before.clone(), before.clone());
            let (mut shown_a, mut shown_b) = (IRect::EMPTY, IRect::EMPTY);
            let stamp = |t: f32, second: bool| Dab {
                flow: 0.4,
                opacity: 0.9,
                angle: 0.3 * t,
                aspect: if (t as u32).is_multiple_of(3) { 0.45 } else { 1.0 },
                grain_depth: 0.7,
                grain_movement: 0.5,
                second: second && brush.dual.is_some(),
                colour: Some(Rgba::from_rgb_hex(if (t as u32).is_multiple_of(2) { 0xF04020 } else { 0x2040F0 })),
                ..dab(200.0 + 0.04 * radius * t + 0.37, 250.0 + 0.015 * radius * t + 0.81, radius)
            };
            let mut parts = 0;
            for k in 0..20 {
                let dabs: Vec<Dab> =
                    (0..6).flat_map(|j| [stamp((k * 6 + j) as f32, false), stamp((k * 6 + j) as f32, true)]).collect();
                parts += dabs.len();
                let r = shared.add_dabs(&dabs);
                shared.apply_changed(&mut a, r);
                let r = alone.add_dabs(&dabs);
                alone.apply_changed(&mut b, r);
                let ahead = [stamp((k * 6 + 7) as f32, false), stamp((k * 6 + 8) as f32, false)];
                shown_a = shared.show_instead(&ahead, &mut a, shown_a);
                shown_b = alone.show_instead(&ahead, &mut b, shown_b);
                assert_eq!(shown_a, shown_b, "{name}: call {k}");
                assert_eq!(a.read_rect(a.bounds()), b.read_rect(b.bounds()), "{name}: call {k}");
            }
            assert!(parts > 100 && shared.touched() == alone.touched(), "{name}");
            assert!(a.read_rect(a.bounds()) != before.read_rect(before.bounds()), "{name}: it painted");
        }
    }

    /// A big airbrush's reach ahead is shown at most once a screen's frame while the pen's samples
    /// come faster: between showings, the stroke's own stamps go on into the tiles it shows on.
    /// After every sample, the tiles showing the reach show it whole as it was shown (the stroke
    /// under it as it was then), the rest the stroke so far, to the byte: the reach is never cut
    /// away along the edges of the tiles the stroke went into (frames showed it in pieces with
    /// straight edges, and clear notches where it was taken away). Shown again, and taken away at
    /// the end, every tile holds the stroke's stamps since.
    #[test]
    fn the_reach_ahead_shows_whole_between_showings_while_the_stroke_goes_on_into_it() {
        let firm = BrushSettings { shape: textures::FIRM_ROUND.into(), ..BrushSettings::new_brush() };
        let soft = BrushSettings::new_brush();
        for (name, brush, radius) in [("firm", &firm, 118.0), ("smooth round", &soft, 96.0)] {
            let colour = Rgba::from_rgb_hex(0x101010);
            let before = Raster::new(1100, 700);
            let mut paint = StrokePaint::new(&before, colour, 1.0, brush, PaintMode::Paint);
            let mut layer = before.clone();
            let mut shown = IRect::EMPTY;
            // the yardsticks: the same stamps, never anything shown; and as they were at the last
            // showing, with what it showed
            let mut truth = paint.clone();
            let mut at_showing = before.clone();
            // a zigzag, a stamp a pixel apart, four to a sample; the line reaches 40 pixels on
            // to the pen, shown again every third sample
            let at = |t: f32| {
                let leg = (t / 160.0).fract();
                let up = ((t / 160.0) as u32).is_multiple_of(2);
                Vec2::new(200.0 + 1.6 * t, if up { 470.0 - 240.0 * leg } else { 230.0 + 240.0 * leg })
            };
            let stamp = |t: f32| {
                let p = at(t);
                Dab { flow: 0.6, ..dab(p.x, p.y, radius) }
            };
            let mut mismatched = Vec::new();
            for k in 0..110u32 {
                let dabs: Vec<Dab> = (0..4).map(|j| stamp((k * 4 + j) as f32)).collect();
                let r = paint.add_dabs(&dabs);
                paint.apply_changed(&mut layer, r);
                let _ = truth.add_dabs(&dabs);
                if k % 3 == 0 {
                    let ahead: Vec<Dab> = (1..=40).map(|j| stamp((k * 4 + 3 + j) as f32)).collect();
                    shown = paint.show_instead(&ahead, &mut layer, shown);
                    let mut with = truth.clone();
                    at_showing = before.clone();
                    with.apply(&mut at_showing, before.bounds());
                    let _ = with.show(&ahead, &mut at_showing);
                }
                // the tiles showing the reach as that showing made them, the rest the stroke now
                let mut want = before.clone();
                truth.clone().apply(&mut want, before.bounds());
                // (the stroke's tiles counted over its area, past the canvas too)
                for &i in &paint.shown_tiles {
                    let (tx, ty) = paint.grid.tile(i);
                    want.set_tile_at(tx, ty, at_showing.tile_at(tx, ty));
                }
                if layer.read_rect(layer.bounds()) != want.read_rect(want.bounds()) {
                    mismatched.push(k);
                }
            }
            assert!(mismatched.is_empty(), "{name}: the layer showed the reach cut after samples {mismatched:?}");
            // taken away for good (the stroke's end): the stroke alone, its every stamp
            let _ = paint.show_instead(&[], &mut layer, shown);
            let mut alone = before.clone();
            truth.apply(&mut alone, before.bounds());
            assert_eq!(layer.read_rect(layer.bounds()), alone.read_rect(alone.bounds()), "{name}");
        }
    }

    #[test]
    fn a_stroke_paints_its_colour_at_its_strength() {
        let mut layer = Raster::new(200, 200);
        let mut s = StrokePaint::round(&layer, Rgba::from_rgb_hex(0xFF0000), 0.5, PaintMode::Paint);
        let r = s.add_dabs(&[dab(100.0, 100.0, 10.0), dab(102.0, 100.0, 10.0), dab(104.0, 100.0, 10.0)]);
        s.apply(&mut layer, r);
        // crossing itself, the stroke stays at half strength
        assert_eq!(layer.pixel(102, 100), [128, 0, 0, 128]);
        assert_eq!(layer.pixel(150, 150), [0, 0, 0, 0]);
        assert_eq!(s.touched(), r);
    }

    #[test]
    fn stamps_shown_only_are_taken_away_by_working_the_pixels_out_again() {
        let mut layer = Raster::new(200, 200);
        let mut s = StrokePaint::round(&layer, Rgba::from_rgb_hex(0xFF0000), 1.0, PaintMode::Paint);
        let r = s.add_dabs(&[dab(50.0, 100.0, 10.0)]);
        s.apply(&mut layer, r);
        let laid = layer.clone();
        let touched = s.touched();
        // shown over what is laid and past it (what it changes: not where the stroke is at the
        // stamps' cap already)
        let shown = s.show(&[dab(58.0, 100.0, 10.0), dab(150.0, 100.0, 10.0)], &mut layer);
        assert_eq!(layer.pixel(150, 100), [255, 0, 0, 255]);
        assert!(shown.x0 <= 61 && shown.x1 >= 160, "{shown:?}");
        assert_eq!(s.touched(), touched, "the stroke is as it was");
        // worked out again: as laid, every pixel
        s.apply(&mut layer, shown);
        let all = layer.bounds();
        assert_eq!(layer.read_rect(all), laid.read_rect(all));
        // the stamps laid for real afterwards still paint where the shown ones were
        let r = s.add_dabs(&[dab(150.0, 100.0, 10.0)]);
        s.apply(&mut layer, r);
        assert_eq!(layer.pixel(150, 100), [255, 0, 0, 255]);
        assert!(s.show(&[], &mut layer).is_empty());
    }

    #[test]
    fn the_eraser_fades_what_was_there_and_leaves_the_rest() {
        let mut layer = Raster::new(100, 100);
        let mut paint = StrokePaint::round(&layer, Rgba::BLACK, 1.0, PaintMode::Paint);
        let r = paint.add_dabs(&[dab(50.0, 50.0, 30.0)]);
        paint.apply(&mut layer, r);
        assert_eq!(layer.pixel(50, 50), [0, 0, 0, 255]);
        let mut erase = StrokePaint::round(&layer, Rgba::BLACK, 1.0, PaintMode::Erase);
        let r = erase.add_dabs(&[dab(40.0, 50.0, 5.0)]);
        erase.apply(&mut layer, r);
        assert_eq!(layer.pixel(40, 50), [0, 0, 0, 0]);
        assert_eq!(layer.pixel(60, 50), [0, 0, 0, 255]);
        // the picture before the stroke is kept whole, for undo
        assert_eq!(erase.before().pixel(40, 50), [0, 0, 0, 255]);
    }

    #[test]
    fn a_locked_transparency_takes_the_colour_and_keeps_every_alpha() {
        // opaque on the left, half see-through in the middle, clear on the right
        let mut layer = Raster::new(90, 20);
        let mut px = Vec::new();
        for _ in 0..20 {
            for x in 0..90 {
                px.extend_from_slice(match x {
                    0..30 => &[255, 0, 0, 255],
                    30..60 => &[0, 0, 128, 128],
                    _ => &[0, 0, 0, 0],
                });
            }
        }
        layer.paste(0, 0, 90, 20, &px);
        let before = layer.clone();
        let dabs: Vec<Dab> = (0..=18).map(|i| dab(i as f32 * 5.0, 10.0, 6.0)).collect();
        // green at half strength over each, the alpha kept: (1 − a)·colour + a·green, times alpha
        let mut s = StrokePaint::round(&layer, Rgba::from_rgb_hex(0x00FF00), 0.5, PaintMode::Paint).keeping_alpha();
        let r = s.add_dabs(&dabs);
        s.apply(&mut layer, r);
        assert_eq!(layer.pixel(15, 10), [128, 128, 0, 255]);
        assert_eq!(layer.pixel(45, 10), [0, 64, 64, 128]);
        assert_eq!(layer.pixel(75, 10), [0; 4]);
        // drawing behind an opaque picture shows nothing: the layer is as it was
        let mut behind = before.clone();
        let mut b = BrushSettings::new_brush();
        b.draw_behind = true;
        let mut s = StrokePaint::new(&behind, Rgba::from_rgb_hex(0x00FF00), 1.0, &b, PaintMode::Paint).keeping_alpha();
        let r = s.add_dabs(&dabs);
        s.apply(&mut behind, r);
        assert_eq!(behind, before);
        // the eraser erases as it would unlocked
        let (mut locked, mut free) = (before.clone(), before.clone());
        for (target, lock) in [(&mut locked, true), (&mut free, false)] {
            let mut e = StrokePaint::round(target, Rgba::BLACK, 0.5, PaintMode::Erase);
            if lock {
                e = e.keeping_alpha();
            }
            let r = e.add_dabs(&dabs);
            e.apply(target, r);
        }
        assert_eq!(locked, free);
        assert_eq!(locked.pixel(15, 10), [128, 0, 0, 128]);
    }

    #[test]
    fn stamps_off_the_canvas_or_not_numbers_paint_nothing() {
        let layer = Raster::new(50, 50);
        let mut s = StrokePaint::round(&layer, Rgba::BLACK, 1.0, PaintMode::Paint);
        // (past the layer's stroke area: its canvas and a quarter of it past each edge, here 12)
        assert_eq!(s.area(), IRect::new(-12, -12, 62, 62));
        assert!(s.add_dabs(&[dab(-100.0, -100.0, 10.0), dab(f32::NAN, 1.0, 3.0)]).is_empty());
        assert!(s.add_dabs(&[Dab { flow: 0.0, ..dab(10.0, 10.0, 3.0) }]).is_empty());
    }

    /// A layer moved 425 to the right of a 300 × 200 page: the page's stroke area lies at -500 to
    /// -50 in its own pixels, left of its own (-75 to 375). A stroke laying within that too keeps
    /// what it lays there, dry and wet, as far as -500 and no farther, says nothing for stamps
    /// there, and still lays its own area; an area past the picture's reach is cut to it. Without
    /// it, the same stroke is cut at -75 (a tester's lines ended inside the page's edge).
    #[test]
    fn a_stroke_laying_within_the_pages_area_too_keeps_what_it_lays_there() {
        let layer = Raster::new(300, 200);
        let page = IRect::new(-500, -50, -50, 250);
        // (pulled all the way to the brush's colour: a wet brush on clear lays its own colour then,
        // not the clear it picks up)
        let line: Vec<Dab> =
            (0..=160).map(|i| Dab { wet: 0.5, attack: 1.0, ..dab(-600.0 + 5.0 * i as f32, 100.0, 12.0) }).collect();
        let far: Vec<Dab> = (0..=5).map(|i| dab(-400.0 + 20.0 * i as f32, 100.0, 12.0)).collect();
        let mut wet = BrushSettings::new_brush();
        wet.wetness = 0.8;
        for (name, brush) in [("dry", BrushSettings::new_brush()), ("wet", wet)] {
            let painted = |also: Option<IRect>| {
                let mut s = StrokePaint::new(&layer, Rgba::BLACK, 1.0, &brush, PaintMode::Paint);
                if let Some(a) = also {
                    s = s.also_within(a);
                }
                assert_eq!(s.is_wet(), name == "wet");
                let outside = s.outside(&far);
                let area = s.area();
                let mut out = layer.clone();
                let r = s.add_dabs(&line);
                s.apply(&mut out, r);
                (out, area, outside)
            };
            let (out, area, outside) = painted(Some(page));
            assert_eq!(area, IRect::new(-500, -50, 375, 250), "{name}");
            assert!(!outside, "{name}");
            // (a wet brush picks up the clear picture: thinner, but laid)
            let least = if name == "wet" { 0 } else { 200 };
            for x in [-499, -400, -200, -60, -50, -1, 100] {
                assert!(out.pixel_at(x, 100)[3] > least, "{name} {x}: {:?}", out.pixel_at(x, 100));
            }
            for x in [-600, -520, -501] {
                assert_eq!(out.pixel_at(x, 100), [0; 4], "{name} {x}");
            }
            let (out, area, outside) = painted(None);
            assert_eq!(area, layer.stroke_area(), "{name}");
            assert!(outside, "{name}");
            assert_eq!(out.pixel_at(-400, 100), [0; 4], "{name}");
            assert!(out.content_bounds().x0 >= -75, "{name}: {:?}", out.content_bounds());
        }
        let s =
            StrokePaint::round(&layer, Rgba::BLACK, 1.0, PaintMode::Paint).also_within(IRect::new(-100_000, 0, 0, 10));
        assert_eq!(s.area().x0, layer.reach().x0);
        assert_eq!(s.area().union(layer.stroke_area()), s.area());
    }

    /// A stroke going past the canvas keeps what it lays there, as far as a quarter of the canvas
    /// past each edge (its stroke area: on 300 × 200, 75 left and right, 50 above and below), and
    /// is cut there; stamps wholly past that lay nothing and say so. The canvas itself takes the
    /// same pixels as a stroke cut to it would.
    #[test]
    fn a_stroke_past_the_canvas_is_kept_a_quarter_page_past_each_edge() {
        let layer = Raster::new(300, 200);
        let mut s = StrokePaint::round(&layer, Rgba::BLACK, 1.0, PaintMode::Paint);
        let area = s.area();
        assert_eq!(area, IRect::new(-75, -50, 375, 250));
        assert_eq!(area, layer.stroke_area());
        // a line from far left of the canvas, across it, to far right, 20 above its top (stamps
        // at every 25 from -600 to 900)
        let line: Vec<Dab> = (0..=60).map(|i| dab(-600.0 + 25.0 * i as f32, -20.0, 12.0)).collect();
        assert!(!s.outside(&line));
        let mut out = layer.clone();
        let r = s.add_dabs(&line);
        s.apply(&mut out, r);
        for x in [-75, -50, -1, 0, 150, 299, 300, 350, 374] {
            assert!(out.pixel_at(x, -20)[3] > 250, "{x}: {:?}", out.pixel_at(x, -20));
        }
        // cut at the area's edges (-76 and 375 lie a pixel from a stamp's middle)
        for x in [-600, -300, -76, 375, 600, 900] {
            assert_eq!(out.pixel_at(x, -20), [0; 4], "{x}");
        }
        assert_eq!(out.pixel_at(150, -40), [0; 4]);
        let b = out.content_bounds();
        let near = |v: i32, want: i32| (v - want).abs() <= 2;
        assert!(b.x0 == -75 && b.x1 == 375 && near(b.y0, -32) && near(b.y1, -8), "{b:?}");
        assert!(out.has_beyond());
        // the canvas untouched, as before
        assert!(out.read_rect(out.bounds()).iter().all(|&v| v == 0));
        // across the canvas's bottom right corner: the same pixels on it as a stroke cut to it
        let corner: Vec<Dab> = (0..=20).map(|i| dab(260.0 + 4.0 * i as f32, 160.0 + 4.0 * i as f32, 15.0)).collect();
        let mut s = StrokePaint::round(&layer, Rgba::BLACK, 1.0, PaintMode::Paint);
        let mut kept = layer.clone();
        let r = s.add_dabs(&corner);
        s.apply(&mut kept, r);
        assert!(kept.pixel_at(330, 230)[3] > 250 && kept.pixel_at(305, 205)[3] > 250);
        assert_eq!(kept.pixel_at(340, 250), [0; 4]);
        assert_eq!(kept.read_rect(kept.bounds()), {
            let mut s = StrokePaint::round(&layer, Rgba::BLACK, 1.0, PaintMode::Paint);
            let mut on = layer.clone();
            let r = s.add_dabs(&corner);
            let page = on.bounds();
            s.apply(&mut on, r.intersect(page));
            on.read_rect(on.bounds())
        });
        // a stroke wholly past the area lays nothing and says so
        let far = [dab(area.x0 as f32 - 40.0, 0.0, 12.0), dab(0.0, area.y1 as f32 + 40.0, 12.0)];
        assert!(s.outside(&far));
        assert!(s.add_dabs(&far).is_empty());
        // the eraser takes it away there too
        let mut e = StrokePaint::round(&out, Rgba::BLACK, 1.0, PaintMode::Erase);
        let r = e.add_dabs(&line);
        e.apply(&mut out, r);
        assert_eq!(out.pixel_at(-50, -20), [0; 4]);
        assert_eq!(out.pixel_at(350, -20), [0; 4]);
    }

    /// An eraser reaches all its picture may hold past the page (its reach), not only a stroke's
    /// area: a picture dropped farther (on 300 × 200, past 375) is taken away where it passes, the
    /// rest kept; where it passes over nothing, no tile is made. A brush still lays no further
    /// than its stroke area.
    #[test]
    fn an_eraser_reaches_all_a_picture_holds_past_the_page() {
        let mut layer = Raster::new(300, 200);
        layer.paste_any(400, 80, 40, 40, &[0, 0, 0, 255].repeat(40 * 40));
        assert_eq!(layer.pixel_at(420, 100), [0, 0, 0, 255]);
        let mut e = StrokePaint::round(&layer, Rgba::BLACK, 1.0, PaintMode::Erase);
        assert_eq!(e.area(), layer.reach());
        assert!(layer.stroke_area().x1 < 400 && layer.reach().x1 > 800, "{:?}", layer.reach());
        let down: Vec<Dab> = (0..=40).map(|i| dab(420.0, 40.0 + 3.0 * i as f32, 6.0)).collect();
        assert!(!e.outside(&down));
        let r = e.add_dabs(&down);
        e.apply(&mut layer, r);
        assert_eq!(layer.pixel_at(420, 100), [0; 4]);
        assert_eq!(layer.pixel_at(405, 100), [0, 0, 0, 255]);
        assert_eq!(layer.pixel_at(435, 100), [0, 0, 0, 255]);
        // over nothing, farther out: no tile made
        let far: Vec<Dab> = (0..=40).map(|i| dab(700.0, 3.0 * i as f32, 6.0)).collect();
        let mut e = StrokePaint::round(&layer, Rgba::BLACK, 1.0, PaintMode::Erase);
        let r = e.add_dabs(&far);
        e.apply(&mut layer, r);
        let column = 700 / TILE as i32;
        assert!(layer.beyond_tiles().is_none_or(|b| !b.keys().any(|&(tx, _)| tx == column)));
        // a brush's area is still its stroke area
        assert_eq!(StrokePaint::round(&layer, Rgba::BLACK, 1.0, PaintMode::Paint).area(), layer.stroke_area());
    }

    #[test]
    fn the_opacity_ceiling_holds_however_often_stamps_land() {
        let mut layer = Raster::new(50, 50);
        let mut s = StrokePaint::round(&layer, Rgba::BLACK, 1.0, PaintMode::Paint);
        let dabs: Vec<_> = (0..20).map(|_| Dab { opacity: 0.4, flow: 0.5, ..dab(25.0, 25.0, 8.0) }).collect();
        let r = s.add_dabs(&dabs);
        s.apply(&mut layer, r);
        assert_eq!(layer.pixel(25, 25)[3], 102);
    }

    #[test]
    fn a_shape_picture_turns_and_flips_with_the_stamp() {
        let mut b = BrushSettings::new_brush();
        b.shape = "tooncraft.texture.shape.flat_tip".into();
        let layer = Raster::new(100, 100);
        let paint = |b: &BrushSettings, angle: f32| {
            let mut s = StrokePaint::new(&layer, Rgba::BLACK, 1.0, b, PaintMode::Paint);
            let mut out = layer.clone();
            let r = s.add_dabs(&[Dab { angle, ..dab(50.0, 50.0, 30.0) }]);
            s.apply(&mut out, r);
            out
        };
        // the flat tip is wide across and thin up and down; turned a quarter it stands up
        let flat = paint(&b, 0.0);
        assert!(flat.pixel(70, 50)[3] > 128 && flat.pixel(50, 70)[3] < 10);
        let turned = paint(&b, std::f32::consts::FRAC_PI_2);
        assert!(turned.pixel(50, 70)[3] > 128 && turned.pixel(70, 50)[3] < 10);
        // it is the same both ways across, so flipping it changes little (pixel 70's middle is
        // pixel 29's mirrored across the stamp's middle at 50)
        let flipped = paint(&BrushSettings { shape_flip_x: true, ..b.clone() }, 0.0);
        assert!(flipped.pixel(70, 50)[3].abs_diff(flat.pixel(29, 50)[3]) <= 2);
        // inverted, the middle is clear and the corners painted
        let inv = paint(&BrushSettings { shape_inverted: true, ..b.clone() }, 0.0);
        assert!(inv.pixel(50, 50)[3] < 10 && inv.pixel(25, 25)[3] > 200);
    }

    #[test]
    fn a_stamps_grain_is_fixed_to_the_canvas_as_far_as_its_movement() {
        let mut b = BrushSettings::new_brush();
        b.grain = "tooncraft.texture.grain.noise".into();
        let layer = Raster::new(96, 48);
        // one stamp at a place, read along a row through it, shifted back by where it was laid
        let row = |movement: f32, at: f32| {
            let mut s = StrokePaint::new(&layer, Rgba::BLACK, 1.0, &b, PaintMode::Paint);
            let mut out = layer.clone();
            let r = s.add_dabs(&[Dab { grain_depth: 1.0, grain_movement: movement, ..dab(at, 24.0, 16.0) }]);
            s.apply(&mut out, r);
            (0..96).map(|x| out.pixel(x, 24)[3]).collect::<Vec<_>>()
        };
        // fixed to the canvas: two stamps overlapping read the same grain where they overlap
        let (a, c) = (row(1.0, 40.0), row(1.0, 50.0));
        assert!((40..50).all(|x| a[x] == c[x]), "{a:?} {c:?}");
        // fixed to the stamp: each the same picture where it lies, shifted with it
        let (a, c) = (row(0.0, 40.0), row(0.0, 50.0));
        assert!((30..50).all(|x| a[x] == c[x + 10]));
        assert!((40..50).any(|x| a[x] != c[x]));
        // the grain's tile is its picture's size times the scale
        let tile = |scale: f32| Look::of(&BrushSettings { grain_scale: scale, ..b.clone() }).grain_tile;
        assert_eq!((tile(1.0), tile(0.5)), (256.0, 128.0));
    }

    #[test]
    fn a_stroke_lies_at_the_least_opacity_and_toward_the_greatest_by_its_strength() {
        let b = BrushSettings { min_opacity: 0.2, max_opacity: 0.6, ..BrushSettings::new_brush() };
        let layer = Raster::new(20, 20);
        let at = |strength: f32| {
            let mut s = StrokePaint::new(&layer, Rgba::BLACK, strength, &b, PaintMode::Paint);
            let mut out = layer.clone();
            let r = s.add_dabs(&[dab(10.0, 10.0, 5.0)]);
            s.apply(&mut out, r);
            out.pixel(10, 10)[3]
        };
        // 0.2, 0.4 and 0.6 of 255
        assert_eq!((at(0.0), at(0.5), at(1.0)), (51, 102, 153));
    }

    #[test]
    fn grain_bites_into_stamps_and_whole_strokes() {
        let mut b = BrushSettings::new_brush();
        b.grain = "tooncraft.texture.grain.noise".into();
        let layer = Raster::new(64, 64);
        let painted = |b: &BrushSettings| {
            let mut s = StrokePaint::new(&layer, Rgba::BLACK, 1.0, b, PaintMode::Paint);
            let mut out = layer.clone();
            let r = s.add_dabs(&[Dab { grain_depth: b.grain_depth, ..dab(32.0, 32.0, 20.0) }]);
            s.apply(&mut out, r);
            (0..64).map(|x| out.pixel(x, 32)[3]).collect::<Vec<_>>()
        };
        let stamp = painted(&b);
        assert!(stamp.iter().filter(|a| **a > 0).any(|a| *a < 200));
        b.grain_mode = GrainMode::PerStroke;
        let stroke = painted(&b);
        assert!(stroke.iter().filter(|a| **a > 0).any(|a| *a < 200));
        b.grain_depth = 0.0;
        assert!(painted(&b).iter().skip(20).take(24).all(|a| *a == 255));
    }

    #[test]
    fn blend_modes_and_drawing_behind_treat_the_picture_under_it() {
        let mut layer = Raster::new(20, 20);
        let mut red = StrokePaint::round(&layer, Rgba::from_rgb_hex(0xFF0000), 1.0, PaintMode::Paint);
        let r = red.add_dabs(&[dab(5.0, 10.0, 4.0)]);
        red.apply(&mut layer, r);
        let b = BrushSettings { draw_behind: true, ..BrushSettings::new_brush() };
        let mut behind = StrokePaint::new(&layer, Rgba::from_rgb_hex(0x0000FF), 1.0, &b, PaintMode::Paint);
        let r = behind.add_dabs(&[dab(8.0, 10.0, 6.0)]);
        behind.apply(&mut layer, r);
        assert_eq!(layer.pixel(5, 10), [255, 0, 0, 255]);
        assert_eq!(layer.pixel(10, 10), [0, 0, 255, 255]);
        let m = BrushSettings { blend_mode: BlendMode::Multiply, ..BrushSettings::new_brush() };
        let mut multiply = StrokePaint::new(&layer, Rgba::from_rgb_hex(0x808080), 1.0, &m, PaintMode::Paint);
        let r = multiply.add_dabs(&[dab(5.0, 10.0, 2.0)]);
        multiply.apply(&mut layer, r);
        assert_eq!(layer.pixel(5, 10), [128, 0, 0, 255]);
    }

    #[test]
    fn the_second_brush_carves_the_first() {
        let mut b = BrushSettings::new_brush();
        let mut kept = None;
        b.set_dual(true, &mut kept);
        let mut layer = Raster::new(60, 20);
        let mut s = StrokePaint::new(&layer, Rgba::BLACK, 1.0, &b, PaintMode::Paint);
        let r = s.add_dabs(&[dab(15.0, 10.0, 8.0), dab(45.0, 10.0, 8.0), Dab { second: true, ..dab(15.0, 10.0, 8.0) }]);
        s.apply(&mut layer, r);
        // multiplied: only where both brushes went
        assert_eq!(layer.pixel(15, 10)[3], 255);
        assert_eq!(layer.pixel(45, 10)[3], 0);
    }

    #[test]
    fn a_stroke_held_in_a_selection_takes_no_more_than_it_covers() {
        // selected: the left part fully, a strip at half, nothing beyond (no tile on the right)
        let mut sel = Raster::new(130, 20);
        sel.paste(0, 0, 30, 20, &[255; 4].repeat(600));
        sel.paste(30, 0, 10, 20, &[128; 4].repeat(200));
        let mut layer = Raster::new(130, 20);
        let mut s = StrokePaint::round(&layer, Rgba::BLACK, 1.0, PaintMode::Paint).held_in(sel);
        let dabs: Vec<Dab> = (0..13).map(|i| dab(5.0 + 10.0 * i as f32, 10.0, 8.0)).collect();
        let r = s.add_dabs(&dabs);
        s.apply(&mut layer, r);
        assert_eq!(layer.pixel(15, 10)[3], 255);
        assert_eq!(layer.pixel(35, 10)[3], 128);
        assert_eq!(layer.pixel(50, 10)[3], 0);
        assert_eq!(layer.pixel(100, 10)[3], 0);
        // a mask of another size is left out
        let free = StrokePaint::round(&layer, Rgba::BLACK, 1.0, PaintMode::Paint).held_in(Raster::new(5, 5));
        assert!(free.clip.is_none());
    }

    #[test]
    fn stamps_of_their_own_colour_leave_it() {
        let b = BrushSettings { hue_jitter: 1.0, ..BrushSettings::new_brush() };
        let mut layer = Raster::new(40, 20);
        let mut s = StrokePaint::new(&layer, Rgba::BLACK, 1.0, &b, PaintMode::Paint);
        let green = Some(Rgba::from_rgb_hex(0x00FF00));
        let r = s.add_dabs(&[dab(10.0, 10.0, 5.0), Dab { colour: green, ..dab(30.0, 10.0, 5.0) }]);
        s.apply(&mut layer, r);
        assert_eq!(layer.pixel(10, 10), [0, 0, 0, 255]);
        assert_eq!(layer.pixel(30, 10), [0, 255, 0, 255]);
    }

    #[test]
    fn stamps_of_their_own_colour_leave_it_without_colour_dynamics() {
        // a brush engine's: an outline in the stroke's colour, then a white body over its middle
        // (no jitter of the brush's own asking for a colour of each stamp)
        let mut layer = Raster::new(40, 40);
        let mut s = StrokePaint::round(&layer, Rgba::BLACK, 1.0, PaintMode::Paint);
        let r = s.add_dabs(&[dab(20.0, 20.0, 12.0)]);
        s.apply(&mut layer, r);
        let white = Some(Rgba::from_rgb_hex(0xFFFFFF));
        let r = s.add_dabs(&[Dab { colour: white, ..dab(20.0, 20.0, 6.0) }]);
        s.apply(&mut layer, r);
        assert_eq!(layer.pixel(20, 20), [255, 255, 255, 255], "the body");
        assert_eq!(layer.pixel(20, 10), [0, 0, 0, 255], "the outline");
    }

    #[test]
    fn a_stretched_stamp_and_a_faded_one_cover_as_their_shape_says() {
        let layer = Raster::new(60, 60);
        let laid = |d: Dab| {
            let mut s = StrokePaint::round(&layer, Rgba::BLACK, 1.0, PaintMode::Paint);
            let mut out = layer.clone();
            let r = s.add_dabs(&[d]);
            s.apply(&mut out, r);
            out
        };
        // 20 wide, a third as tall: across to x 38, up and down only to y 33
        let wide = laid(Dab { aspect: 1.0 / 3.0, ..dab(30.0, 30.0, 10.0) });
        assert_eq!((wide.pixel(37, 30)[3], wide.pixel(30, 32)[3]), (255, 255));
        assert_eq!((wide.pixel(30, 35)[3], wide.pixel(30, 25)[3]), (0, 0));
        // turned a quarter it stands up
        let tall = laid(Dab { aspect: 1.0 / 3.0, angle: std::f32::consts::FRAC_PI_2, ..dab(30.0, 30.0, 10.0) });
        assert_eq!((tall.pixel(30, 37)[3], tall.pixel(37, 30)[3]), (255, 0));
        // faded across: nearly whole at its left side (the round's own edge softening it a little),
        // about half in the middle (118 and 137 either side of it), nearly none at its right
        let faded = laid(Dab { gradation: 1.0, ..dab(30.0, 30.0, 10.0) });
        let (left, middle, right) = (faded.pixel(21, 30)[3], faded.pixel(30, 30)[3], faded.pixel(38, 30)[3]);
        assert!(left > 235 && (middle as i32 - 118).abs() <= 2 && right < 15, "{left} {middle} {right}");
        assert_eq!(faded.pixel(29, 30)[3], 137);
        // bled from 0.5 to 0.6: the soft part of the rim (under half covered) is cut, the middle stays
        let rimmed = laid(dab(30.3, 30.0, 10.0));
        let bled = laid(Dab { bleed: (0.5, 0.6), ..dab(30.3, 30.0, 10.0) });
        let soft: Vec<u32> = (30..45).filter(|&x| (10..127).contains(&rimmed.pixel(x, 30)[3])).collect();
        assert!(!soft.is_empty() && soft.iter().all(|&x| bled.pixel(x, 30)[3] == 0), "{soft:?}");
        assert_eq!(bled.pixel(30, 30)[3], 255);
    }

    /// A brush engine's dab made hard by its threshold (a half, none of what is under it kept), as
    /// a brush with anti-aliasing off: every pixel it lays is whole or clear, the pixels it covers
    /// by more than half whole; the same dab without one keeps its soft rim. With a soft share of a
    /// half, the rim between a quarter and a half covered stays as it is.
    #[test]
    fn a_dab_made_hard_by_its_threshold_lays_whole_pixels() {
        let layer = Raster::new(60, 60);
        let alphas = |d: Dab| -> Vec<u8> {
            let mut s = StrokePaint::round(&layer, Rgba::BLACK, 1.0, PaintMode::Paint);
            let mut out = layer.clone();
            let r = s.add_dabs(&[d]);
            s.apply(&mut out, r);
            (0..60_u32).flat_map(|y| (0..60_u32).map(move |x| (x, y))).map(|(x, y)| out.pixel(x, y)[3]).collect()
        };
        // turned and squashed, off the pixels' middles
        let shaped = |threshold: [f32; 2]| Dab { angle: 0.4, aspect: 0.7, threshold, ..dab(30.3, 29.6, 10.0) };
        let (smooth, hard, eased) = (alphas(shaped([0.0; 2])), alphas(shaped([0.5, 0.0])), alphas(shaped([0.5, 0.5])));
        let soft = |a: &[u8]| a.iter().filter(|&&v| v != 0 && v != 255).count();
        let inked = |a: &[u8]| a.iter().filter(|&&v| v != 0).count();
        println!(
            "soft pixels: {} smooth, {} hard, {} eased; inked: {} smooth, {} hard",
            soft(&smooth),
            soft(&hard),
            soft(&eased),
            inked(&smooth),
            inked(&hard)
        );
        assert!(soft(&smooth) > 40, "the dab without a threshold keeps its soft rim");
        assert_eq!(soft(&hard), 0, "made hard: whole pixels or none");
        for (k, (&s, &h)) in smooth.iter().zip(&hard).enumerate() {
            // (pixels a hair either side of half covered could round either way)
            if s >= 130 {
                assert_eq!(h, 255, "pixel {k}: {s} covered paints fully");
            } else if s <= 125 {
                assert_eq!(h, 0, "pixel {k}: {s} covered paints nothing");
            }
        }
        // a soft share: what is over a quarter but not over half stays as it is
        assert!(soft(&eased) > 0 && soft(&eased) < soft(&smooth), "{} of {}", soft(&eased), soft(&smooth));
        assert!(eased.iter().all(|&v| v == 0 || v == 255 || (62..=130).contains(&v)), "eased rim");
        // a threshold of none (0, below, or not a number) leaves the coverage as it is
        let none = |threshold: [f32; 2]| Dab { threshold, ..dab(0.0, 0.0, 1.0) }.made_hard(0.3);
        assert_eq!((none([0.0, 0.0]), none([-0.5, 0.0]), none([f32::NAN, 0.0])), (None, None, None));
        // the whole threshold: anything covered paints fully; a soft share not a number is none
        assert_eq!(Dab { threshold: [1.0, 0.0], ..dab(0.0, 0.0, 1.0) }.made_hard(0.01), Some(1.0));
        assert_eq!(Dab { threshold: [0.5, f32::NAN], ..dab(0.0, 0.0, 1.0) }.made_hard(0.4), Some(0.0));
    }

    /// A brush engine's dab laid behind: where the layer before the stroke was opaque it leaves it
    /// as it was, where that was clear it lays its own colour, where that was half clear the earlier
    /// paint over its colour (premultiplied: the earlier half plus half its colour, whole); a dab
    /// not behind covers all three. In one stroke it still lays over the stroke's own paint where
    /// the earlier picture was clear, and brings that picture back over it where it was opaque; a
    /// plain dab after it lays over it as over any.
    #[test]
    fn a_dab_laid_behind_goes_under_the_paint_before_the_stroke() {
        // red, opaque up to x 25 and half clear to x 30, clear past it
        let mut layer = Raster::new(60, 60);
        let row: Vec<u8> = (0..60)
            .flat_map(|x| match x {
                0..25 => [255, 0, 0, 255],
                25..30 => [128, 0, 0, 128],
                _ => [0; 4],
            })
            .collect();
        layer.paste(0, 0, 60, 60, &row.repeat(60));
        let (blue, green) = (Rgba::new(0.0, 0.0, 1.0, 1.0), Rgba::new(0.0, 1.0, 0.0, 1.0));
        // a hard round of radius 14 at the middle, in its own colour
        let at = |colour: Rgba, behind: bool| Dab {
            colour: Some(colour),
            behind,
            threshold: [1.0, 0.0],
            ..dab(30.0, 30.0, 14.0)
        };
        let laid = |dabs: &[Dab]| {
            let mut s = StrokePaint::round(&layer, Rgba::BLACK, 1.0, PaintMode::Paint);
            let mut out = layer.clone();
            for d in dabs {
                let r = s.add_dabs(std::slice::from_ref(d));
                s.apply(&mut out, r);
            }
            [22, 27, 36].map(|x| out.pixel(x, 30))
        };
        let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(&p, q)| p.abs_diff(q) <= 2);
        let check = |got: [[u8; 4]; 3], want: [[u8; 4]; 3], what: &str| {
            assert!(got.iter().zip(want).all(|(&g, w)| near(g, w)), "{what}: {got:?}, not {want:?}");
        };
        let (red, half, b, g) = ([255, 0, 0, 255], [128, 0, 127, 255], [0, 0, 255, 255], [0, 255, 0, 255]);
        check(laid(&[at(blue, true)]), [red, half, b], "behind");
        check(laid(&[at(blue, false)]), [b, b, b], "not behind");
        check(laid(&[at(green, false), at(blue, true)]), [red, half, b], "behind over the stroke's own");
        check(laid(&[at(blue, true), at(green, false)]), [g, g, g], "a plain dab over one behind");
        // none says so: the colour it lays is its own
        assert_eq!(dab(0.0, 0.0, 1.0).behind_colour([0.2, 0.4, 0.6], [255, 0, 0, 255]), None);
    }

    #[test]
    fn auto_fill_fills_the_outline_the_pen_drew() {
        let mut layer = Raster::new(100, 100);
        let mut s = StrokePaint::round(&layer, Rgba::from_rgb_hex(0x0000FF), 1.0, PaintMode::Paint);
        // a square loop 20 … 80, drawn as stamps along its sides
        let square = [Vec2::new(20.0, 20.0), Vec2::new(80.0, 20.0), Vec2::new(80.0, 80.0), Vec2::new(20.0, 80.0)];
        let r = s.fill_path(&square);
        assert_eq!(r, IRect::new(20, 20, 80, 80));
        s.apply(&mut layer, r);
        assert_eq!(layer.pixel(50, 50), [0, 0, 255, 255]);
        assert_eq!((layer.pixel(20, 20)[3], layer.pixel(79, 79)[3]), (255, 255));
        assert_eq!((layer.pixel(10, 50), layer.pixel(80, 50)), ([0; 4], [0; 4]));
        // a pixel half inside, half covered
        let mut s = StrokePaint::round(&layer, Rgba::BLACK, 1.0, PaintMode::Paint);
        let half = [Vec2::new(0.0, 0.0), Vec2::new(10.5, 0.0), Vec2::new(10.5, 4.0), Vec2::new(0.0, 4.0)];
        let mut out = Raster::new(100, 100);
        let r = s.fill_path(&half);
        s.apply(&mut out, r);
        assert_eq!((out.pixel(9, 1)[3], out.pixel(10, 1)[3]), (255, 128));
        // fewer than three places, or a place not a number: nothing
        let mut s = StrokePaint::round(&layer, Rgba::BLACK, 1.0, PaintMode::Paint);
        assert!(s.fill_path(&square[..2]).is_empty());
        assert!(s.fill_path(&[square[0], square[1], Vec2::new(f32::NAN, 3.0)]).is_empty());
        // an outline crossing itself (two triangles meeting at the middle) fills both, not the gaps
        // above and below the crossing
        let eight = [Vec2::new(10.0, 10.0), Vec2::new(90.0, 90.0), Vec2::new(90.0, 10.0), Vec2::new(10.0, 90.0)];
        let mut s = StrokePaint::round(&Raster::new(100, 100), Rgba::BLACK, 1.0, PaintMode::Paint);
        let mut out = Raster::new(100, 100);
        let r = s.fill_path(&eight);
        s.apply(&mut out, r);
        assert_eq!((out.pixel(80, 50)[3], out.pixel(20, 50)[3], out.pixel(50, 20)[3]), (255, 255, 0));
    }

    #[test]
    fn auto_fill_is_quick_on_a_long_outline() {
        // a 2000-place circle across a 1024 px canvas: one pass of scanlines (bound 2 s in a debug
        // build; it prints the time)
        let layer = Raster::new(1024, 1024);
        let mut s = StrokePaint::round(&layer, Rgba::BLACK, 1.0, PaintMode::Paint);
        let ring: Vec<Vec2> = (0..2000)
            .map(|i| {
                let t = i as f32 / 2000.0 * std::f32::consts::TAU;
                Vec2::new(512.0 + 480.0 * t.cos(), 512.0 + 480.0 * t.sin())
            })
            .collect();
        let start = std::time::Instant::now();
        let r = s.fill_path(&ring);
        let took = start.elapsed();
        println!("auto fill of a 2000-place ring over 960 px: {took:?}");
        assert!(r.width() >= 958 && took.as_secs_f32() < 2.0, "{took:?}");
    }

    #[test]
    fn a_wet_brush_carries_what_it_picks_up_and_its_attack_brings_its_own_colour() {
        // red on the left (x < 30), clear beyond; a blue wet brush dragged from 20 to 70, a pen
        // sample a pixel
        let base = {
            let mut r = Raster::new(100, 20);
            r.paste(0, 0, 30, 20, &[255, 0, 0, 255].repeat(600));
            r
        };
        let stroke = |wetness: f32, attack: f32| {
            let b = BrushSettings { wetness, attack, smoothing: 0.0, ..BrushSettings::new_brush() };
            let mut layer = base.clone();
            let mut builder = crate::brush::StrokeBuilder::new(
                &b,
                10.0,
                crate::brush::stroke::Colours { primary: Rgba::from_rgb_hex(0x0000FF), secondary: Rgba::WHITE },
                3,
            );
            let mut s = StrokePaint::new(&layer, Rgba::from_rgb_hex(0x0000FF), 1.0, &b, PaintMode::Paint);
            assert!(s.is_wet());
            for x in 20..=70 {
                let dabs = builder.add(crate::brush::Sample::new(x as f32, 10.0, 1.0));
                let r = s.add_dabs(&dabs);
                s.apply(&mut layer, r);
            }
            layer
        };
        // wet, no attack: red carried past where it was, no blue at all
        let carried = stroke(0.9, 0.0);
        let p = carried.pixel(40, 10);
        assert!(p[0] > 150 && p[2] == 0 && p[3] > 200, "{p:?}");
        // a whole attack lays the brush's own colour
        let own = stroke(0.9, 1.0);
        let p = own.pixel(40, 10);
        assert!(p[2] > 240 && p[0] < 10, "{p:?}");
        // a tenth of the way to blue at each pen sample: both, the red falling off along the stroke as
        // blue takes over
        let half = stroke(0.9, 0.1);
        let (near, far) = (half.pixel(35, 10), half.pixel(60, 10));
        assert!(near[0] > far[0] && far[2] > near[2], "{near:?} {far:?}");
        // a nearly dry brush (it takes up all but a hundredth) over the clear keeps what it carried:
        // its pick-up there is nothing
        let dry = stroke(0.01, 0.0);
        assert!(dry.pixel(50, 10)[0] > 200, "{:?}", dry.pixel(50, 10));
        // nothing beyond the stroke
        assert_eq!(carried.pixel(90, 10), [0; 4]);
    }

    #[test]
    fn a_wet_brushs_next_stroke_carries_nothing_of_what_the_last_picked_up() {
        // as on the iPad (2026-11-25): a red wet brush (wetness 25 %, attack 30 %, 20 px, spacing
        // 5 %) dragged out of a blue patch carries blue along; its next stroke, started on the clear,
        // carries none of it: it fades in from clear to the brush's red
        let red = Rgba::from_rgb_hex(0xC93732);
        let b =
            BrushSettings { wetness: 0.25, attack: 0.3, spacing: 0.05, smoothing: 0.0, ..BrushSettings::new_brush() };
        let mut layer = Raster::new(420, 90);
        layer.paste(0, 0, 70, 45, &[0, 117, 216, 255].repeat(70 * 45));
        let colours = crate::brush::stroke::Colours { primary: red, secondary: Rgba::WHITE };
        // the pen's samples 20 px apart, as sparse as a finger's moves through the test driver
        let draw = |layer: &mut Raster, y: f32, xs: std::ops::RangeInclusive<i32>| {
            let mut builder = crate::brush::StrokeBuilder::new(&b, 20.0, colours, 3);
            let mut s = StrokePaint::new(layer, red, 1.0, &b, PaintMode::Paint);
            for x in xs.step_by(20) {
                let dabs = builder.add(crate::brush::Sample::new(x as f32, y, 1.0));
                let r = s.add_dabs(&dabs);
                s.apply(layer, r);
            }
        };
        draw(&mut layer, 22.0, 30..=230);
        let carried = layer.pixel(120, 22);
        println!("the first stroke 50 px out of the blue: {carried:?}");
        // more blue than the brush's own red has (50)
        assert!(carried[2] > 80, "the first stroke carries blue: {carried:?}");
        draw(&mut layer, 70.0, 60..=400);
        let along: Vec<[u8; 4]> = (60..=400).step_by(20).map(|x| layer.pixel(x, 70)).collect();
        println!("the second stroke along its length: {along:?}");
        // no blue in it anywhere: as red as the brush (blue a quarter of red, as #C93732's)
        assert!(along.iter().all(|p| u32::from(p[2]) * 4 <= u32::from(p[0]) + 8), "{along:?}");
        // fading in from the clear: faint at its start, near whole further on
        let (start, later) = (along[0][3], along[along.len() - 2][3]);
        assert!(start < 140 && later > 230, "{start} {later}");
    }

    #[test]
    fn a_wet_stroke_keeps_to_a_selection_and_a_locked_transparency() {
        let b = BrushSettings { wetness: 0.5, attack: 1.0, smoothing: 0.0, ..BrushSettings::new_brush() };
        // a selection of the left half
        let mut sel = Raster::new(60, 20);
        sel.paste(0, 0, 30, 20, &[255; 4].repeat(600));
        let mut layer = Raster::new(60, 20);
        let mut s = StrokePaint::new(&layer, Rgba::from_rgb_hex(0x00FF00), 1.0, &b, PaintMode::Paint).held_in(sel);
        let dabs: Vec<Dab> =
            (0..12).map(|i| Dab { attack: 1.0, wet: 0.5, ..dab(5.0 + 5.0 * i as f32, 10.0, 6.0) }).collect();
        for d in &dabs {
            let r = s.add_dabs(std::slice::from_ref(d));
            s.apply(&mut layer, r);
        }
        assert_eq!(layer.pixel(15, 10), [0, 255, 0, 255]);
        assert_eq!(layer.pixel(45, 10), [0; 4]);
        // a locked transparency: the clear stays clear, the opaque takes the colour
        let mut layer = Raster::new(60, 20);
        layer.paste(0, 0, 30, 20, &[255, 0, 0, 255].repeat(600));
        let mut s = StrokePaint::new(&layer, Rgba::from_rgb_hex(0x00FF00), 1.0, &b, PaintMode::Paint).keeping_alpha();
        for d in &dabs {
            let r = s.add_dabs(std::slice::from_ref(d));
            s.apply(&mut layer, r);
        }
        let p = layer.pixel(15, 10);
        assert!(p[1] > 200 && p[3] == 255, "{p:?}");
        assert_eq!(layer.pixel(45, 10), [0; 4]);
        // an eraser with wetness erases as any other
        let e = StrokePaint::new(
            &layer,
            Rgba::BLACK,
            1.0,
            &BrushSettings { blend_mode: BlendMode::Erase, ..b.clone() },
            PaintMode::Paint,
        );
        assert!(!e.is_wet());
    }

    /// How a textured shape's small stamps read their picture: straight from it (before) or from
    /// the shape drawn at the stamp's size (now). Each stamp is laid at 16 places a part of a
    /// pixel apart; the flicker is how much its whole coverage changes between them (spread over
    /// mean), the error each pixel's coverage against the picture's average over that pixel's
    /// area (8 × 8 points a pixel).
    #[test]
    fn small_textured_stamps_read_the_shape_drawn_at_their_size_and_stop_speckling() {
        let brush = |id: &str| BrushSettings { shape: id.into(), anti_aliasing: true, ..BrushSettings::new_brush() };
        let mut worst = (0.0f32, 0.0f32);
        for id in [textures::CHALK_SCRUB, textures::DRY_SCRUB, textures::BRISTLE_ROWS] {
            let look = Look::of(&brush(id));
            let shape = look.shape.unwrap();
            for diameter in [3.0f32, 6.0, 12.0] {
                let r = diameter / 2.0;
                let mut stats: [(Vec<f32>, f32, usize); 2] = Default::default();
                for k in 0..16 {
                    let (fx, fy) = ((k % 4) as f32 / 4.0, (k / 4) as f32 / 4.0);
                    let d = Dab::round(50.0 + fx, 50.0 + fy, r);
                    let cell = look.cell(&d);
                    assert!(cell.is_some(), "{id} {diameter}");
                    // the picture as a stamp lays it: its edges at the drawn pixels' middles, a
                    // pixel of the drawn size in from the square's edges all round
                    let n = cell.as_ref().map_or(1, |c| c.size()) as f32;
                    let inset = if n > 1.0 { n / (n - 1.0) } else { 1.0 };
                    for (which, cell) in [None, cell.as_deref()].into_iter().enumerate() {
                        let mut total = 0.0;
                        for y in 40..61 {
                            for x in 40..61 {
                                let (dx, dy) = (x as f32 + 0.5 - d.x, y as f32 + 0.5 - d.y);
                                let c = look.coverage(&d, cell, 1.0, 0.0, dx, dy);
                                total += c;
                                // the picture's average over this pixel
                                let mut truth = 0.0;
                                for j in 0..8 {
                                    for i in 0..8 {
                                        let (sx, sy) =
                                            (dx - 0.5 + (i as f32 + 0.5) / 8.0, dy - 0.5 + (j as f32 + 0.5) / 8.0);
                                        let (u, v) = (sx / r * inset, sy / r * inset);
                                        let inside = u.abs() <= 1.0 && v.abs() <= 1.0;
                                        if inside {
                                            truth += shape.sample((u + 1.0) / 2.0, (v + 1.0) / 2.0);
                                        }
                                    }
                                }
                                let e = c - truth / 64.0;
                                stats[which].1 += e * e;
                                stats[which].2 += 1;
                            }
                        }
                        stats[which].0.push(total);
                    }
                }
                let flicker = |t: &[f32]| {
                    let mean = t.iter().sum::<f32>() / t.len() as f32;
                    let var = t.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / t.len() as f32;
                    var.sqrt() / mean.max(1e-6)
                };
                let (before, now) = (flicker(&stats[0].0), flicker(&stats[1].0));
                let (e0, e1) = ((stats[0].1 / stats[0].2 as f32).sqrt(), (stats[1].1 / stats[1].2 as f32).sqrt());
                println!(
                    "{id} {diameter:>4} px: flicker {:.1} % -> {:.1} %, error per pixel {e0:.3} -> {e1:.3}",
                    before * 100.0,
                    now * 100.0
                );
                worst = (worst.0.max(now / before.max(1e-6)), worst.1.max(e1 / e0.max(1e-6)));
            }
        }
        println!("worst ratios now / before: flicker {:.2}, error {:.2}", worst.0, worst.1);
        assert!(worst.0 < 0.5, "flicker at least halved at every size: {worst:?}");
        assert!(worst.1 < 0.7, "each pixel nearer the picture's average: {worst:?}");
    }

    #[test]
    fn a_large_smooth_round_is_worked_out_with_the_drawn_ones_edge() {
        // at the size where a smooth round stops reading its drawn picture: worked out, it lays the
        // ink the drawn picture of that size would (within a percent), about a pixel narrower than
        // its size
        let look = Look::of(&BrushSettings::new_brush());
        let d = Dab::round(50.0, 50.0, ROUND_DRAWN_MOST / 2.0);
        assert!(look.cell(&d).is_none(), "worked out from here");
        let round = textures::find(crate::brush::ROUND_SHAPE).unwrap();
        let drawn = crate::brush::atlas::cell(round, ROUND_DRAWN_MOST).unwrap();
        let ink = |cell: Option<&crate::brush::atlas::ShapeCell>| {
            let mut total = 0.0;
            for y in 0..100 {
                for x in 0..100 {
                    total += look.coverage(&d, cell, 1.0, 0.0, x as f32 + 0.5 - d.x, y as f32 + 0.5 - d.y);
                }
            }
            total
        };
        let (from_picture, worked) = (ink(Some(&drawn)), ink(None));
        assert!((worked / from_picture - 1.0).abs() < 0.01, "{from_picture} {worked}");
        let across = 2.0 * (worked / std::f32::consts::PI).sqrt();
        assert!((across - (ROUND_DRAWN_MOST - 1.0)).abs() < 0.3, "{across}");
    }

    #[test]
    fn a_dual_brush_paints_dry_whatever_its_wetness() {
        let layer = Raster::new(50, 50);
        let wet = BrushSettings { wetness: 1.0, ..BrushSettings::new_brush() };
        assert!(StrokePaint::new(&layer, Rgba::BLACK, 1.0, &wet, PaintMode::Paint).is_wet());
        let dual = BrushSettings { dual: Some(Box::new(BrushSettings::new_brush())), ..wet };
        assert!(!StrokePaint::new(&layer, Rgba::BLACK, 1.0, &dual, PaintMode::Paint).is_wet());
    }

    /// A pixel brush's 14 px disc stamped without anti-aliasing at a whole-pixel place lays the
    /// disc's own pixels, the same wherever in its pixel the stamp's middle falls.
    #[test]
    fn a_hard_pixel_disc_lands_on_whole_pixels() {
        let brush =
            BrushSettings { shape: textures::PIXEL_DISC.into(), anti_aliasing: false, ..BrushSettings::new_brush() };
        let look = Look::of(&brush);
        let laid = |cx: f32, cy: f32| {
            let d = Dab::round(cx, cy, 7.0);
            let cell = look.cell(&d);
            (0..30)
                .flat_map(|y| (0..30).map(move |x| (x, y)))
                .filter(|&(x, y)| {
                    look.coverage(&d, cell.as_deref(), 1.0, 0.0, x as f32 + 0.5 - d.x, y as f32 + 0.5 - d.y) > 0.0
                })
                .collect::<Vec<_>>()
        };
        let at = laid(15.0, 15.0);
        // 14 rows and 14 columns, symmetric, all or nothing
        let (xs, ys): (Vec<i32>, Vec<i32>) = at.iter().copied().unzip();
        assert_eq!((xs.iter().min(), xs.iter().max()), (Some(&8), Some(&21)));
        assert_eq!((ys.iter().min(), ys.iter().max()), (Some(&8), Some(&21)));
        for &(x, y) in &at {
            assert!(at.contains(&(29 - x, y)) && at.contains(&(x, 29 - y)));
        }
        // the middle moved within its pixel's reach lays the same pixels
        assert_eq!(laid(15.2, 14.9), at);
    }

    /// A stroke given a set of pictures of its own lays each stamp from the one it names (past the
    /// last, the last), flipped as it says on top of the brush's own flips.
    #[test]
    fn a_stroke_given_tips_lays_each_stamp_from_the_one_it_names() {
        let half =
            |left: bool| -> Vec<u8> { (0..16 * 16).map(|i| if ((i % 16) < 8) == left { 255 } else { 0 }).collect() };
        let left = textures::import("test.tips.left", "Left", TextureKind::Shape, 16, half(true)).unwrap();
        let right = textures::import("test.tips.right", "Right", TextureKind::Shape, 16, half(false)).unwrap();
        let tips: &'static [&'static BrushTexture] = Box::leak(vec![left, right].into_boxed_slice());
        let laid = |dab: Dab| {
            let mut target = Raster::new(40, 40);
            let mut p = StrokePaint::new(&target, Rgba::BLACK, 1.0, &BrushSettings::new_brush(), PaintMode::Paint)
                .with_tips(tips, &[]);
            let r = p.add_dabs(&[dab]);
            p.apply(&mut target, r);
            let rgba = target.read_rect(target.bounds());
            let a = |x: usize| rgba[(20 * 40 + x) * 4 + 3];
            (a(14), a(25))
        };
        let at = Dab::round(20.0, 20.0, 10.0);
        let (l, r) = laid(at);
        assert!(l > 200 && r == 0, "the first: its left half ({l}, {r})");
        let (l, r) = laid(Dab { tip: 1, ..at });
        assert!(l == 0 && r > 200, "the second: its right half ({l}, {r})");
        let (l, r) = laid(Dab { tip: 9, ..at });
        assert!(l == 0 && r > 200, "past them, the last ({l}, {r})");
        let (l, r) = laid(Dab { flip: [true, false], ..at });
        assert!(l == 0 && r > 200, "the first mirrored across ({l}, {r})");
        // without tips: the brush's own round
        let mut target = Raster::new(40, 40);
        let mut p = StrokePaint::new(&target, Rgba::BLACK, 1.0, &BrushSettings::new_brush(), PaintMode::Paint);
        let r = p.add_dabs(&[Dab { tip: 1, ..at }]);
        p.apply(&mut target, r);
        let rgba = target.read_rect(target.bounds());
        assert!(rgba[(20 * 40 + 14) * 4 + 3] > 200 && rgba[(20 * 40 + 25) * 4 + 3] > 200);
    }

    /// Two stamps over the same pixel: capped they build up over each other, the strongest keeps
    /// the stronger, gradual adds its alpha of what is left, squared.
    #[test]
    fn stamps_build_up_over_each_other_as_the_strongest_or_gradually() {
        let laid = |build: BuildUp, flows: [f32; 2]| {
            let mut target = Raster::new(20, 20);
            let mut p = StrokePaint::new(&target, Rgba::BLACK, 1.0, &BrushSettings::new_brush(), PaintMode::Paint)
                .building(build, BuildUp::Capped);
            for flow in flows {
                let r = p.add_dabs(&[Dab { flow, ..Dab::round(10.0, 10.0, 6.0) }]);
                p.apply(&mut target, r);
            }
            f32::from(target.read_rect(target.bounds())[(10 * 20 + 10) * 4 + 3]) / 255.0
        };
        let near = |a: f32, b: f32| (a - b).abs() < 1.5 / 255.0;
        assert!(near(laid(BuildUp::Capped, [0.5, 0.5]), 0.75));
        assert!(near(laid(BuildUp::Strongest, [0.5, 0.3]), 0.5));
        assert!(near(laid(BuildUp::Strongest, [0.3, 0.5]), 0.5));
        // 0.5, then 0.5 of what is left squared: 0.5 + 0.5 · 0.25
        assert!(near(laid(BuildUp::Gradual, [0.5, 0.5]), 0.625));
    }
}
