//! The document: a project of scenes; a scene (a clip) of animation layers over a paper colour; an
//! animation layer of drawings placed along the frames; a drawing of its own stack of drawing
//! layers, each a picture.
//!
//! Frames are numbered from 1. A drawing shows from its `start` frame for `length` frames.

use crate::audio::{AudioUse, Sound};
use crate::blending::{self, Blend};
use crate::camera::Camera;
use crate::colour::Rgba;
use crate::effects::Effect;
use crate::geom::{Affine, IRect, Vec2};
use crate::group_loop::RowTime;
use crate::groups::{self, Group, Nested};
use crate::keyframes::{Keyframes, OPACITY};
use crate::mask::Masking;
use crate::parallax::ParallaxLink;
use crate::projfile::FileIds;
use crate::raster::Raster;
use crate::symbol::{Symbol, SymbolUse};
use crate::text::{self, TextArt};
use crate::transform::{Parent, Transform, parents_at};
use crate::vector::VectorArt;
use crate::vector::path_layer::{self, PathArt};

/// Ids are unique within a project.
pub type Id = u64;

/// The project's sizes and rates, kept within what the app allows.
pub const MIN_SIDE: u32 = 1;
pub const MAX_SIDE: u32 = 4096;
pub const MIN_FPS: u32 = 1;
pub const MAX_FPS: u32 = 60;
pub const DEFAULT_FPS: u32 = 24;

/// A rate a file gives (frames a second) kept as it is when it isn't a whole number (within a
/// ten-thousandth) and lies within [`MIN_FPS`]–[`MAX_FPS`]: see [`Clip::exact_fps`].
pub fn exact_rate(fr: f64) -> Option<f64> {
    let whole = (fr - fr.round()).abs() < 1e-4;
    (fr.is_finite() && !whole && fr >= f64::from(MIN_FPS) && fr <= f64::from(MAX_FPS)).then_some(fr)
}
pub const DEFAULT_SIZE: (u32, u32) = (1920, 1080);

/// One layer of a drawing: a picture, or vector shapes (drawn into the picture for showing).
#[derive(Clone, Debug, PartialEq)]
pub struct DrawingLayer {
    pub id: Id,
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    /// 0..1.
    pub opacity: f32,
    /// The fill tool finds its areas on this layer (one at most in a drawing).
    pub fill_reference: bool,
    /// Its transparency is locked: painting on it changes only the colour of what is there (a
    /// pixel layer's; its row's lock does the same to every pixel layer on it).
    pub alpha_lock: bool,
    /// The picture: what is painted, or a vector layer's shapes as drawn.
    pub pixels: Raster,
    /// A vector layer's shapes; none for a pixel layer.
    pub vector: Option<VectorArt>,
    /// Its properties' keyframes, at frames counted from 0 at its drawing's first frame.
    pub keyframes: Keyframes,
    /// Its effects, run first to last.
    pub effects: Vec<Effect>,
    /// Where its content shows (its plain values; keys in `keyframes` override them).
    pub transform: Transform,
    /// The groups it is in within its drawing, outermost first: their transforms and keys (kept
    /// from the list by `Drawing::settle_groups`).
    pub groups: Vec<Parent>,
    /// Masked by the layer under it, or used as a mask.
    pub masking: Masking,
    /// How it meets what is under it (Normal; a vector layer or a group can be Pass Through).
    pub blend: Blend,
    /// A group of the layers right after it that are deeper (it has no picture of its own).
    pub group: Option<Group>,
    /// 0 at the drawing's top level, one more inside each group.
    pub depth: usize,
    /// A symbol layer's clip and how it runs (its picture is the clip's frame drawn for the frame
    /// shown: see `symbol`); none for any other layer.
    pub symbol: Option<SymbolUse>,
    /// A path layer's path and style (its picture is them drawn for the frame shown); none for any
    /// other layer.
    pub path: Option<PathArt>,
    /// A text layer's string and style (its picture is them laid out and drawn for the frame
    /// shown); none for any other layer.
    pub text: Option<TextArt>,
    /// A sound row's piece of sound (it has no picture); none for any other layer.
    pub audio: Option<AudioUse>,
    /// A layer of no kind yet: made by the Layers panel's + › Layer and empty, a placeholder
    /// in files (kind 7, the base layer's fields alone). It is held as a pixel layer, and takes the
    /// kind of what is first put on it (see [`DrawingLayer::is_untyped`]).
    pub untyped: bool,
}

impl Nested for DrawingLayer {
    fn depth(&self) -> usize {
        self.depth
    }
    fn set_depth(&mut self, depth: usize) {
        self.depth = depth;
    }
    fn is_group(&self) -> bool {
        self.group.is_some()
    }
    fn is_collapsed(&self) -> bool {
        self.group.is_some_and(|g| g.collapsed)
    }
    fn is_guide(&self) -> bool {
        self.masking.guide
    }
}

impl Nested for AnimationLayer {
    fn depth(&self) -> usize {
        self.depth
    }
    fn set_depth(&mut self, depth: usize) {
        self.depth = depth;
    }
    fn is_group(&self) -> bool {
        self.group.is_some()
    }
    fn is_collapsed(&self) -> bool {
        self.group.is_some_and(|g| g.collapsed)
    }
    fn is_guide(&self) -> bool {
        self.masking.guide
    }
}

/// Each entry's groups' transforms and keys, outermost first, from where it sits in `list`.
fn parents_in<T: Nested>(list: &[T], place: impl Fn(&T) -> Parent) -> Vec<Vec<Parent>> {
    (0..list.len())
        .map(|i| groups::ancestors(list, i).into_iter().filter_map(|g| list.get(g)).map(&place).collect())
        .collect()
}

impl DrawingLayer {
    pub fn is_vector(&self) -> bool {
        self.vector.is_some()
    }

    pub fn is_group(&self) -> bool {
        self.group.is_some()
    }

    pub fn is_symbol(&self) -> bool {
        self.symbol.is_some()
    }

    pub fn is_path(&self) -> bool {
        self.path.is_some()
    }

    pub fn is_text(&self) -> bool {
        self.text.is_some()
    }

    /// A piece of sound (on a sound row): no picture.
    pub fn is_audio(&self) -> bool {
        self.audio.is_some()
    }

    /// A plain pixel layer: painted on, not drawn from shapes, a path, a text or a clip, nor a
    /// group, nor a piece of sound.
    /// Whether it has no kind yet: made untyped and still holding nothing (no pixels, effects or
    /// keys), so what is first put on it gives it its kind.
    pub fn is_untyped(&self) -> bool {
        self.untyped
            && self.is_pixel()
            && self.effects.is_empty()
            && self.keyframes.channels.iter().all(|c| c.keys.is_empty())
            && self.pixels.is_clear()
    }

    pub fn is_pixel(&self) -> bool {
        !self.is_vector()
            && !self.is_group()
            && !self.is_symbol()
            && !self.is_path()
            && !self.is_text()
            && !self.is_audio()
    }

    /// The shapes its picture is drawn from: a vector layer's, or what a path layer drew last.
    pub fn shapes(&self) -> Option<&VectorArt> {
        self.vector.as_ref().or_else(|| self.path.as_ref().map(|p| &p.drawn))
    }

    /// The box round what it shows, in its own pixels (shapes and pixels past the canvas included;
    /// a text's box with its stroke; a symbol drawn through its clip's camera: the camera's
    /// rectangle).
    pub fn content_bounds(&self) -> IRect {
        if let Some(t) = &self.text {
            return t.bounds();
        }
        if let Some((w, h)) = self.symbol.as_ref().and_then(|u| u.framed) {
            return IRect::from_size(w, h);
        }
        match self.shapes() {
            Some(art) => art.bounds(),
            None => self.pixels.content_bounds(),
        }
    }

    /// The box a perspective or a warp of its own works over, where that isn't the box round its
    /// ink: a symbol drawn through its clip's camera takes the camera's rectangle, whatever moves
    /// in it (the box round what it shows made the whole picture jump whenever a part of it reached
    /// farther out, and wasn't the box the effect's handles stand on), any other symbol the box
    /// round its clip's layers' boxes (see [`SymbolUse::holds`]), a picture as its file has it the
    /// file's crop.
    ///
    /// [`SymbolUse::holds`]: crate::symbol::SymbolUse::holds
    pub fn bend_box(&self) -> Option<IRect> {
        match &self.symbol {
            Some(u) => u.framed.map(|(w, h)| IRect::from_size(w, h)).or(u.holds),
            None if self.is_pixel() => self.pixels.file_box(),
            None => None,
        }
    }

    /// The box a perspective or a warp of its own works over, which its handles stand on, and which
    /// it adds to the box of one on a group or a row holding it.
    pub fn bent_over(&self) -> IRect {
        self.bend_box().unwrap_or_else(|| self.content_bounds())
    }

    /// A path or text layer whose keys change what it draws gets its picture for `local` (frames
    /// from its drawing's first); whether it was drawn again.
    pub fn show_at(&mut self, local: i64) -> bool {
        if let Some(t) = self.text.as_mut() {
            if t.drawn_at == local {
                return false;
            }
            if !text::keyed(&self.keyframes) {
                t.drawn_at = local;
                return false;
            }
            self.pixels = t.draw(&self.keyframes, local, self.pixels.width(), self.pixels.height());
            return true;
        }
        let Some(p) = self.path.as_mut() else { return false };
        if p.drawn_at == local {
            return false;
        }
        // drawn the same on every frame: only the frame is kept, for a change to draw it there
        if !path_layer::keyed(&self.keyframes) {
            p.drawn_at = local;
            return false;
        }
        self.pixels = p.draw(&self.keyframes, local, self.pixels.width(), self.pixels.height());
        true
    }

    /// Whether [`DrawingLayer::show_at`] would draw its picture again for `local`: a path or text
    /// layer whose keys change what it draws, not drawn there yet.
    pub fn draws_at(&self, local: i64) -> bool {
        match (self.text.as_ref(), self.path.as_ref()) {
            (Some(t), _) => t.drawn_at != local && text::keyed(&self.keyframes),
            (None, Some(p)) => p.drawn_at != local && path_layer::keyed(&self.keyframes),
            (None, None) => false,
        }
    }

    /// The frame its keyed path or text was last drawn at (none: it has no keys changing it).
    pub fn keyed_drawn_at(&self) -> Option<i64> {
        match (self.text.as_ref(), self.path.as_ref()) {
            (Some(t), _) => text::keyed(&self.keyframes).then_some(t.drawn_at),
            (None, Some(p)) => path_layer::keyed(&self.keyframes).then_some(p.drawn_at),
            (None, None) => None,
        }
    }

    /// Takes `pixels` as its path or text drawn for `local` (drawn elsewhere, from the same keys).
    pub fn take_drawn(&mut self, local: i64, pixels: Raster) {
        if let Some(t) = self.text.as_mut() {
            t.drawn_at = local;
        } else if let Some(p) = self.path.as_mut() {
            p.drawn_at = local;
        } else {
            return;
        }
        self.pixels = pixels;
    }

    /// Its opacity at `local` (frames from its drawing's first): its keys', where it has any.
    pub fn opacity_at(&self, local: i64) -> f32 {
        self.keyframes.float_at(OPACITY, local).unwrap_or(self.opacity).clamp(0.0, 1.0)
    }

    /// Its transform at `local` (frames from its drawing's first): its keys' values over its plain
    /// ones, then (with `modifiers`, while effects show) its Noise and Spin effects, in order; `fps`
    /// is the scene's rate.
    pub fn transform_at(&self, local: i64, fps: u32, modifiers: bool) -> Transform {
        if modifiers {
            crate::effects::modifiers::transform_at(&self.effects, &self.transform, &self.keyframes, local, fps)
        } else {
            self.transform.tweened(&self.keyframes, local)
        }
    }

    /// The map from its content to its drawing's space (the canvas, unless its row is in a group)
    /// at `local`: its own transform, then its groups'.
    pub fn matrix_at(&self, local: i64, fps: u32, modifiers: bool) -> Affine {
        self.transform_at(local, fps, modifiers).matrix().then(parents_at(&self.groups, local))
    }

    /// The middle of what it shows (its own coordinates; a text's box's), none when it is empty.
    pub fn content_centre(&self) -> Option<Vec2> {
        if let Some(t) = &self.text {
            return (!t.bounds().is_empty()).then(|| t.centre());
        }
        let r = self.content_bounds();
        (!r.is_empty()).then(|| Vec2::new((r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0))
    }

    /// Keeps the pivot on the middle of its content while it follows it and no transform keys are
    /// kept, moving the position so nothing shows moved. Whether it changed.
    pub fn settle_pivot(&mut self) -> bool {
        if !self.transform.auto_pivot || crate::transform::has_keys(&self.keyframes) {
            return false;
        }
        let Some(centre) = self.content_centre() else { return false };
        if self.transform.pivot == Some(centre) {
            return false;
        }
        self.transform = self.transform.with_pivot(centre);
        true
    }

    /// A vector layer's picture drawn again from its shapes, a path layer's from its path, a text
    /// layer's from its text (for the frame it was drawn for last).
    pub fn redraw(&mut self) {
        let (w, h) = (self.pixels.width(), self.pixels.height());
        if let Some(art) = &self.vector {
            self.pixels = art.render_reaching(w, h);
        } else if let Some(p) = self.path.as_mut() {
            self.pixels = p.draw(&self.keyframes, p.drawn_at, w, h);
        } else if let Some(t) = self.text.as_mut() {
            self.pixels = t.draw(&self.keyframes, t.drawn_at, w, h);
        }
    }

    /// As [`DrawingLayer::redraw`], a vector layer's picture only within `area` (canvas pixels):
    /// the rest kept as it is.
    pub fn redraw_within(&mut self, area: IRect) {
        match &self.vector {
            Some(art) => art.render_within(&mut self.pixels, area),
            None => self.redraw(),
        }
    }

    /// Its picture made `width` × `height` (copied from a canvas of another size): what is painted
    /// stays where it was from the top left, not scaled, and a vector layer is drawn again.
    pub fn fit_canvas(&mut self, width: u32, height: u32) {
        if (self.pixels.width(), self.pixels.height()) == (width, height) {
            return;
        }
        let mut px = Raster::new(width, height);
        if self.vector.is_none()
            && self.path.is_none()
            && self.text.is_none()
            && let Some((r, bytes)) = self.pixels.cropped()
        {
            px.paste(r.x0, r.y0, r.width(), r.height(), &bytes);
        }
        self.pixels = px;
        self.redraw();
    }

    /// Whether nothing is drawn on it (a group: always; a text layer: when its text is empty).
    pub fn is_clear(&self) -> bool {
        match (&self.vector, &self.path, &self.text) {
            (Some(art), _, _) => art.is_empty(),
            (None, Some(p), _) => p.is_empty(),
            (None, None, Some(t)) => t.is_empty(),
            (None, None, None) => self.pixels.is_clear(),
        }
    }

    /// Its transform and keys, as a group passes them on.
    pub fn as_parent(&self) -> Parent {
        Parent {
            transform: self.transform,
            keyframes: self.keyframes.clone(),
            parallax: crate::parallax::depth_of(&self.effects),
        }
    }

    /// The parallax depth of its chain in its drawing: those of the groups round it, and its own.
    pub fn parallax_depth(&self) -> f32 {
        self.groups.iter().map(|g| g.parallax).sum::<f32>() + crate::parallax::depth_of(&self.effects)
    }
}

/// One drawing on an animation layer, showing from `start` for `length` frames.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    pub id: Id,
    pub start: u32,
    pub length: u32,
    /// Its own layers, the top one first.
    pub layers: Vec<DrawingLayer>,
}

impl Drawing {
    /// The last frame it shows on.
    pub fn end(&self) -> u32 {
        self.start.saturating_add(self.length.max(1) - 1)
    }

    pub fn covers(&self, frame: u32) -> bool {
        self.start <= frame && frame <= self.end()
    }

    /// Moves every key it holds (its layers', their effects' and their groups') `by` frames, as
    /// its first frame moves the other way with its frames kept where they show.
    pub fn shift_keys(&mut self, by: i64) {
        for l in &mut self.layers {
            l.keyframes.shift(by);
            for e in &mut l.effects {
                e.keyframes.shift(by);
            }
            for g in &mut l.groups {
                g.keyframes.shift(by);
            }
        }
    }

    /// Whether nothing is drawn on any of its layers.
    pub fn is_clear(&self) -> bool {
        self.layers.iter().all(DrawingLayer::is_clear)
    }

    /// Moves layer `from` (counted from the top) to place `to` (counted once it has moved); whether
    /// it moved.
    pub fn move_layer(&mut self, from: usize, to: usize) -> bool {
        move_item(&mut self.layers, from, to)
    }

    /// The box round what group `g` holds at `local` (frames from its first), in the group's own
    /// space (`[x0, y0, x1, y1]`): the box `content` gives each layer in it (empty to leave one
    /// out), carried there through the layer's transform and those of the groups between. None
    /// when nothing in it is drawn.
    pub fn group_bounds(
        &self,
        g: usize,
        local: i64,
        fps: u32,
        modifiers: bool,
        mut content: impl FnMut(&DrawingLayer) -> IRect,
    ) -> Option<[f32; 4]> {
        let group = self.layers.get(g).filter(|l| l.is_group())?;
        let back = group.matrix_at(local, fps, false).inverse()?;
        let mut b = None;
        for l in self.layers.get(g + 1..groups::block_end(&self.layers, g)).unwrap_or_default() {
            if l.is_group() {
                continue;
            }
            take_in(&mut b, l.matrix_at(local, fps, modifiers).then(back), content(l));
        }
        b
    }

    /// Whether layer `g` is a vector group: a group holding path layers only, one at least, right
    /// inside it (a group inside it makes it a plain one).
    pub fn is_vector_group(&self, g: usize) -> bool {
        if !self.layers.get(g).is_some_and(DrawingLayer::is_group) {
            return false;
        }
        let children = groups::children(&self.layers, g);
        !children.is_empty() && children.iter().all(|&c| self.layers.get(c).is_some_and(DrawingLayer::is_path))
    }

    /// Keeps each layer's groups' transforms (`DrawingLayer::groups`) as the list has them.
    pub fn settle_groups(&mut self) {
        groups::normalise(&mut self.layers);
        let parents = parents_in(&self.layers, DrawingLayer::as_parent);
        for (l, p) in self.layers.iter_mut().zip(parents) {
            l.groups = p;
        }
    }
}

/// A row of the timeline: drawings placed along the frames, in order, never overlapping.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimationLayer {
    pub id: Id,
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    /// Shows its neighbouring drawings faintly while another layer is selected.
    pub onion_skin: bool,
    /// 0..1, over every drawing on it.
    pub opacity: f32,
    /// The fill tool finds its areas on this row (one at most in a scene).
    pub fill_reference: bool,
    /// The transparency of every pixel layer on it is locked (see [`DrawingLayer::alpha_lock`]).
    pub alpha_lock: bool,
    pub drawings: Vec<Drawing>,
    /// Its effects, run first to last over everything on it.
    pub effects: Vec<Effect>,
    /// The groups it is in, outermost first: their transforms and keys (kept from the list by
    /// `Clip::settle_groups`).
    pub groups: Vec<Parent>,
    /// Masked by the row under it, or used as a mask.
    pub masking: Masking,
    /// How it meets what is under it: Pass Through (its layers each with their own, at full
    /// opacity), or laid together first with a mode of its own.
    pub blend: Blend,
    /// A group of the rows right after it that are deeper (it has no drawings of its own).
    pub group: Option<Group>,
    /// 0 at the scene's top level, one more inside each group.
    pub depth: usize,
    /// A group's transform and keys, which it passes on to the rows in it (at frames from the
    /// scene's first, counted from 0); a camera's place.
    pub transform: Transform,
    pub keyframes: Keyframes,
    /// The scene's camera (it has no drawings): its settings; its place is the row's transform.
    pub camera: Option<Camera>,
    /// A sound row: its drawings are pieces of sound (see [`DrawingLayer::audio`]), heard unless
    /// it is muted.
    pub sound: bool,
    pub muted: bool,
    /// A video row: the video it shows (one drawing over its frames, holding one layer that is
    /// given the video's picture at each frame; nothing of it is kept in files but the row).
    pub video: Option<Id>,
    /// The scene's camera as parallax reads it (kept by `Clip::settle_groups`; see
    /// [`crate::parallax`]).
    pub parallax: ParallaxLink,
    /// A transform layer (it has no drawings and draws nothing): its box; its place is the row's
    /// transform.
    pub transform_layer: Option<crate::hierarchy::TransformLayer>,
    /// What it follows through the scene's transform hierarchy, in place of its groups (kept by
    /// `Clip::settle_groups`; none when the hierarchy doesn't reach it).
    pub followed: Option<crate::hierarchy::Followed>,
}

impl AnimationLayer {
    pub fn is_group(&self) -> bool {
        self.group.is_some()
    }

    pub fn is_camera(&self) -> bool {
        self.camera.is_some()
    }

    /// Whether drawings go on it (not a group of rows, not the camera, not a video, not a
    /// transform layer).
    pub fn holds_drawings(&self) -> bool {
        self.group.is_none() && self.camera.is_none() && self.video.is_none() && self.transform_layer.is_none()
    }

    pub fn is_video(&self) -> bool {
        self.video.is_some()
    }

    /// The camera's map from its own space to the canvas at scene frame `frame` (from 1), in a
    /// scene at `fps`: its transform there, changed by its shown modifiers (Noise, Spin, Orient
    /// Along Motion Path) with `modifiers` (while effects show).
    pub fn camera_matrix_at(&self, frame: u32, fps: u32, modifiers: bool) -> Affine {
        let local = i64::from(frame) - 1;
        let own = if modifiers {
            crate::effects::modifiers::transform_at(&self.effects, &self.transform, &self.keyframes, local, fps)
                .matrix()
        } else {
            crate::camera::matrix_at(&self.transform, &self.keyframes, frame)
        };
        // then what it follows in the transform hierarchy
        match &self.followed {
            Some(f) => own.then(f.matrix_at(frame, modifiers)),
            None => own,
        }
    }

    /// Whether it shows at scene frame `frame` (from 1): a group only within its frames.
    pub fn shows_on(&self, frame: u32) -> bool {
        self.group.is_none_or(|g| g.start.is_none_or(|s| frame >= s) && g.end.is_none_or(|e| frame <= e))
    }

    /// Its opacity at scene frame `frame` (from 1): a group's keys', where it has any.
    pub fn opacity_at(&self, frame: u32) -> f32 {
        self.keyframes.float_at(OPACITY, i64::from(frame) - 1).unwrap_or(self.opacity).clamp(0.0, 1.0)
    }

    /// The map from a group of rows' own space to the canvas at scene frame `frame` (from 1): its
    /// transform there, then its groups', then (with `parallax`, while effects show) its parallax.
    pub fn group_matrix_at(&self, frame: u32, parallax: bool) -> Affine {
        let local = i64::from(frame) - 1;
        let m = self.transform.tweened(&self.keyframes, local).matrix().then(self.parents_at_frame(frame, parallax));
        m.then(self.parallax_at(frame, 0.0, parallax))
    }

    /// The map from its own space to the canvas at scene frame `frame` (from 1), parallax left
    /// out: its groups' maps (each read at `frame`), or what it follows in the transform
    /// hierarchy instead (its modifiers with `modifiers`).
    pub fn parents_at_frame(&self, frame: u32, modifiers: bool) -> Affine {
        match &self.followed {
            Some(f) => {
                let n = self.groups.len();
                let inner = self.groups.get(n.saturating_sub(f.inner_groups)..).unwrap_or_default();
                parents_at(inner, i64::from(frame) - 1).then(f.matrix_at(frame, modifiers))
            }
            None => parents_at(&self.groups, i64::from(frame) - 1),
        }
    }

    /// The map from drawing layer `layer`'s content to the canvas at scene frame `frame` (from 1),
    /// `local` frames into its drawing: the layer's own, then its row's groups' (each read at
    /// `frame`: right for a row with no looping group round it; see [`AnimationLayer::world_at`]),
    /// then (with `modifiers`, while effects show) the parallax of its chain.
    pub fn world_of(&self, layer: &DrawingLayer, frame: u32, local: i64, fps: u32, modifiers: bool) -> Affine {
        let m = layer.matrix_at(local, fps, modifiers);
        let m = if self.groups.is_empty() && self.followed.is_none() {
            m
        } else {
            m.then(self.parents_at_frame(frame, modifiers))
        };
        m.then(self.parallax_at(frame, layer.parallax_depth(), modifiers))
    }

    /// The map from drawing layer `layer`'s content to the canvas with the row at `time`, `local`
    /// frames into its drawing: the layer's own, then each of its row's groups' at the frame that
    /// group sees, then (with `modifiers`) the parallax of its chain.
    pub fn world_at(&self, layer: &DrawingLayer, time: &RowTime, local: i64, fps: u32, modifiers: bool) -> Affine {
        let m = layer.matrix_at(local, fps, modifiers).then(self.parents_matrix(time, modifiers));
        m.then(self.parallax_at(time.scene_frame(), layer.parallax_depth(), modifiers))
    }

    /// The map from a group of rows' own space to the canvas with it at `time` (its own frame the
    /// one it sees): its transform there, then its groups' at theirs, then (with `parallax`) its
    /// parallax.
    pub fn group_matrix_in(&self, time: &RowTime, parallax: bool) -> Affine {
        let own = self.transform.tweened(&self.keyframes, i64::from(time.frame) - 1).matrix();
        own.then(self.parents_matrix(time, parallax)).then(self.parallax_at(time.scene_frame(), 0.0, parallax))
    }

    /// The map from its own space (its drawings' layers' parent space) to the canvas with it at
    /// `time`: its groups' maps (rows themselves aren't moved), then (with `parallax`) its
    /// parallax.
    pub fn space_at(&self, time: &RowTime, parallax: bool) -> Affine {
        self.parents_matrix(time, parallax).then(self.parallax_at(time.scene_frame(), 0.0, parallax))
    }

    /// The parallax depth the row itself brings (see [`crate::parallax`]): the top-level row's or
    /// top-level group of rows' it is in; the camera none.
    pub fn parallax_root_depth(&self) -> f32 {
        if self.is_camera() {
            return 0.0;
        }
        if let Some(f) = &self.followed {
            return f.root_depth;
        }
        self.groups.first().map_or_else(|| crate::parallax::depth_of(&self.effects), |g| g.parallax)
    }

    /// The move parallax gives what it shows at scene frame `frame` (from 1), `extra` the depth of
    /// the chain inside its drawing: none unless `on` and the scene's camera moves it.
    pub fn parallax_at(&self, frame: u32, extra: f32, on: bool) -> Affine {
        match self.parallax.0.as_ref() {
            Some(camera) if on => camera.shift(frame, self.parallax_root_depth() + extra),
            _ => Affine::IDENTITY,
        }
    }

    /// Its groups' maps, the innermost first, each at the frame it sees in `time`; for a row the
    /// transform hierarchy reaches, the groups inside the one it follows by, then what it follows
    /// (at the scene's frame, its modifiers with `modifiers`).
    fn parents_matrix(&self, time: &RowTime, modifiers: bool) -> Affine {
        let n = self.groups.len();
        let from = self.followed.as_ref().map_or(0, |f| n.saturating_sub(f.inner_groups));
        let m = self
            .groups
            .iter()
            .enumerate()
            .skip(from)
            .rev()
            .fold(Affine::IDENTITY, |m, (k, p)| m.then(p.matrix_at(i64::from(time.group_frame(k, n)) - 1)));
        match &self.followed {
            Some(f) => m.then(f.matrix_at(time.scene_frame(), modifiers)),
            None => m,
        }
    }
}

/// The channel the paper's colour is keyed on (its frames from the clip's first at 0).
pub const PAPER_COLOUR: &str = "co";

/// The paper's row beside its colour and switches: its name, whether it is locked, its effects
/// (kept, listed and edited as any layer's; they draw nothing, the paper having no extent of its
/// own for them to work on) and its colour's keys ([`PAPER_COLOUR`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Paper {
    pub name: String,
    pub locked: bool,
    pub effects: Vec<Effect>,
    pub keyframes: Keyframes,
}

impl Default for Paper {
    fn default() -> Paper {
        Paper { name: PAPER_NAME.to_owned(), locked: false, effects: Vec::new(), keyframes: Keyframes::default() }
    }
}

/// The paper's row's name as the app makes it.
pub const PAPER_NAME: &str = "Background";

/// A scene: its own timeline of animation layers over a paper colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub id: Id,
    pub name: String,
    pub fps: u32,
    /// Its rate as its file or video gives it when that isn't a whole number (a video's 29.97):
    /// its frames are counted at `fps` (that rate rounded), its time runs at this (see
    /// [`Clip::rate`]).
    pub exact_fps: Option<f64>,
    /// The timeline's rows, the top one first.
    pub layers: Vec<AnimationLayer>,
    /// The "Background" row: the paper's colour, and whether it shows.
    pub background: Rgba,
    pub background_visible: bool,
    /// The paper fills everything round the page too (else the page alone).
    pub background_infinite: bool,
    /// The paper shows where the clip is drawn for a symbol layer (else never there).
    pub background_in_symbols: bool,
    /// The paper's row's own: its name, lock, effects and colour keys.
    pub paper: Paper,
    /// The frame (from 1) the project's thumbnail shows of it.
    pub thumbnail_frame: u32,
    /// Its transform hierarchy: rows parented to rows (see [`crate::hierarchy`]).
    pub hierarchy: crate::hierarchy::Hierarchy,
    /// Its frame markers, in the order they were made (see [`crate::markers`]).
    pub markers: Vec<crate::markers::FrameMarker>,
}

impl Clip {
    /// The frames a second its time runs at: its own rate when that isn't whole (and `fps` is
    /// still that rate rounded), else `fps`. Playback, its sound and the symbols showing it go by
    /// this, so a 29.97 clip's frames keep with its sound.
    pub fn rate(&self) -> f64 {
        match self.exact_fps {
            Some(r) if r.is_finite() && r.round() == f64::from(self.fps) => r,
            _ => f64::from(self.fps.max(1)),
        }
    }

    /// Whether a layer of no kind yet in it was given something (see [`Clip::settle_untyped`]).
    pub fn untyped_to_settle(&self) -> bool {
        self.layers
            .iter()
            .flat_map(|r| r.drawings.iter())
            .flat_map(|d| d.layers.iter())
            .any(|l| l.untyped && !l.is_untyped())
    }

    /// Every layer of no kind yet in it that something was put on keeps the kind it took (a pixel
    /// layer's, unless it became another), so taking that away again leaves the kind.
    pub fn settle_untyped(&mut self) {
        for l in self.layers.iter_mut().flat_map(|r| r.drawings.iter_mut()).flat_map(|d| d.layers.iter_mut()) {
            if l.untyped && !l.is_untyped() {
                l.untyped = false;
            }
        }
    }

    /// The paper's colour on frame `frame` (from 1): its keys' there (their frames from the clip's
    /// first at 0), else its plain colour; opaque.
    pub fn paper_colour_at(&self, frame: u32) -> Rgba {
        let keyed = self.paper.keyframes.channel(PAPER_COLOUR).and_then(|c| c.colour_at(i64::from(frame) - 1));
        keyed.unwrap_or(self.background).with_alpha(1.0)
    }

    /// The number of frames: up to the latest frame a top-level row reaches (its last drawing's
    /// end; a group of rows' own last frame when it has one, as a looping group repeats what is in
    /// it up to there, else what is in it), at least one.
    pub fn length(&self) -> u32 {
        let top = (0..self.layers.len()).filter(|&i| self.layers.get(i).is_some_and(|r| r.depth == 0));
        top.map(|i| self.last_frame(i)).max().unwrap_or(1).max(1)
    }

    /// Moves row `from` (counted from the top) to place `to` (counted once it has moved), with its
    /// drawings; whether it moved.
    pub fn move_row(&mut self, from: usize, to: usize) -> bool {
        move_item(&mut self.layers, from, to)
    }

    /// The box round what group of rows `g` shows on scene frame `frame` (from 1), in the group's
    /// own space (`[x0, y0, x1, y1]`): the box `content` gives each layer of each row's drawing
    /// there (empty to leave one out), carried there through the layer's and the rows' groups'
    /// transforms. None when nothing in it is drawn there.
    pub fn row_group_bounds(
        &self,
        g: usize,
        frame: u32,
        modifiers: bool,
        mut content: impl FnMut(&AnimationLayer, &DrawingLayer) -> IRect,
    ) -> Option<[f32; 4]> {
        let group = self.layers.get(g).filter(|r| r.is_group())?;
        let times = self.row_times(frame);
        let back = group.group_matrix_in(times.get(g)?.as_ref()?, modifiers).inverse()?;
        let mut b = None;
        let end = groups::block_end(&self.layers, g);
        for (row, time) in self.layers.iter().zip(&times).take(end).skip(g + 1) {
            let Some(time) = time else { continue };
            let Some(d) = row.drawing_at(time.frame).and_then(|i| row.drawings.get(i)) else { continue };
            let local = i64::from(time.frame) - i64::from(d.start);
            for l in d.layers.iter().filter(|l| !l.is_group()) {
                take_in(&mut b, row.world_at(l, time, local, self.fps, modifiers).then(back), content(row, l));
            }
        }
        b
    }

    /// The scene's camera's row (the first camera row; a scene has one at most), if any.
    pub fn camera_row(&self) -> Option<usize> {
        self.layers.iter().position(AnimationLayer::is_camera)
    }

    /// The scene's camera at frame `frame` (from 1): its settings and its map from its own space to
    /// the canvas there (its modifiers applied, as exports draw it).
    pub fn camera_at(&self, frame: u32) -> Option<(Camera, Affine)> {
        self.camera_with(frame, true)
    }

    /// As [`Clip::camera_at`], its modifiers applied only with `modifiers` (while effects show).
    pub fn camera_with(&self, frame: u32, modifiers: bool) -> Option<(Camera, Affine)> {
        let row = self.layers.get(self.camera_row()?)?;
        Some((row.camera?, row.camera_matrix_at(frame, self.fps, modifiers)))
    }

    /// Keeps each row's groups' transforms, and each drawing layer's, as the lists have them, and
    /// the scene's camera as parallax reads it on every row.
    pub fn settle_groups(&mut self) {
        groups::normalise(&mut self.layers);
        let place = |r: &AnimationLayer| Parent {
            transform: r.transform,
            keyframes: r.keyframes.clone(),
            parallax: crate::parallax::depth_of(&r.effects),
        };
        let parents = parents_in(&self.layers, place);
        let camera = self.parallax_camera();
        for (r, p) in self.layers.iter_mut().zip(parents) {
            r.groups = p;
        }
        // what each row follows in the transform hierarchy, from the groups just kept
        let followed = self.followed();
        for (r, f) in self.layers.iter_mut().zip(followed) {
            r.followed = f;
            r.parallax = ParallaxLink(camera.clone());
            for d in &mut r.drawings {
                d.settle_groups();
            }
        }
    }
}

/// Grows the box `b` (`[x0, y0, x1, y1]`) to take in the corners of `r` carried by `m`.
pub(crate) fn take_in(b: &mut Option<[f32; 4]>, m: Affine, r: IRect) {
    if r.is_empty() {
        return;
    }
    let corners =
        [(r.x0, r.y0), (r.x1, r.y0), (r.x0, r.y1), (r.x1, r.y1)].map(|(x, y)| m.apply(Vec2::new(x as f32, y as f32)));
    if !corners.iter().all(|c| c.is_finite()) {
        return;
    }
    for c in corners {
        *b = Some(match *b {
            None => [c.x, c.y, c.x, c.y],
            Some([x0, y0, x1, y1]) => [x0.min(c.x), y0.min(c.y), x1.max(c.x), y1.max(c.y)],
        });
    }
}

/// Moves the item at `from` in `list` to `to`, its place once moved; whether it moved (not when
/// they are the same or either is outside the list).
pub fn move_item<T>(list: &mut Vec<T>, from: usize, to: usize) -> bool {
    if from == to || from >= list.len() || to >= list.len() {
        return false;
    }
    let item = list.remove(from);
    list.insert(to, item);
    true
}

/// A project's symbol clips: shared between copies of the project (a frame drawn away from it,
/// an undo step) until one of them changes them, which then takes a list of its own.
#[derive(Clone, Debug, Default)]
pub struct Symbols(std::sync::Arc<Vec<Symbol>>, u64);

/// The stamps symbol lists take as they are made or reached to be changed (see [`Symbols::stamp`]).
static SYMBOLS_STAMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn next_symbols_stamp() -> u64 {
    SYMBOLS_STAMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl std::ops::Deref for Symbols {
    type Target = Vec<Symbol>;

    fn deref(&self) -> &Vec<Symbol> {
        &self.0
    }
}

impl std::ops::DerefMut for Symbols {
    fn deref_mut(&mut self) -> &mut Vec<Symbol> {
        self.1 = next_symbols_stamp();
        std::sync::Arc::make_mut(&mut self.0)
    }
}

impl PartialEq for Symbols {
    fn eq(&self, other: &Symbols) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0) || *self.0 == *other.0
    }
}

impl From<Vec<Symbol>> for Symbols {
    fn from(list: Vec<Symbol>) -> Symbols {
        Symbols(std::sync::Arc::new(list), next_symbols_stamp())
    }
}

impl FromIterator<Symbol> for Symbols {
    fn from_iter<I: IntoIterator<Item = Symbol>>(iter: I) -> Symbols {
        Symbols::from(iter.into_iter().collect::<Vec<Symbol>>())
    }
}

impl IntoIterator for Symbols {
    type Item = Symbol;
    type IntoIter = std::vec::IntoIter<Symbol>;

    fn into_iter(self) -> Self::IntoIter {
        std::sync::Arc::try_unwrap(self.0).unwrap_or_else(|shared| (*shared).clone()).into_iter()
    }
}

impl<'a> IntoIterator for &'a Symbols {
    type Item = &'a Symbol;
    type IntoIter = std::slice::Iter<'a, Symbol>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl Symbols {
    /// Whether `other` is the same list, shared (neither changed since one was copied).
    pub fn shares(&self, other: &Symbols) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }

    /// A number for the list as it is: another whenever it is reached to be changed, the same for
    /// copies of it neither has changed since.
    pub fn stamp(&self) -> u64 {
        self.1
    }
}

/// What plugins keep in a project: by plugin id, each key's JSON value.
pub type PluginData = std::collections::BTreeMap<String, serde_json::Map<String, serde_json::Value>>;

/// A project: its name, canvas size and scenes.
#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub scenes: Vec<Clip>,
    /// Its symbol clips (each with its own canvas), shown by symbol layers.
    pub symbols: Symbols,
    /// Its sound files, placed along the frames by sound rows.
    pub sounds: Vec<Sound>,
    /// Its videos, shown by video rows in their own clips.
    pub videos: Vec<crate::video::Video>,
    /// The Library's folders over its clips.
    pub folders: Vec<crate::folders::Folder>,
    /// Its drawing guides and ruler, once read from its file or first changed (none: as a new
    /// project has them, and not written).
    pub guides: Option<crate::guides::Guides>,
    /// What each plugin keeps in it, by the plugin's id: its keys and their JSON values (travels
    /// with the file; empty for none).
    pub plugin_data: PluginData,
    /// Its own UUID and those its objects have in its file.
    pub file: FileIds,
    next_id: Id,
}

impl Project {
    /// Every drawing layer: the scenes' and the symbol clips'.
    pub fn drawing_layers(&self) -> impl Iterator<Item = &DrawingLayer> {
        self.scenes
            .iter()
            .chain(self.symbols.iter().map(|s| &*s.clip))
            .flat_map(|clip| clip.layers.iter())
            .flat_map(|row| row.drawings.iter())
            .flat_map(|d| d.layers.iter())
    }

    /// Changes every drawing layer's picture (the scenes' and the symbol clips') that `wants` picks;
    /// the symbol list, and each symbol clip, reached to be changed only when one of its pictures
    /// is picked (a clip shared with other copies of the project stays shared otherwise).
    pub fn change_pictures(&mut self, wants: impl Fn(&Raster) -> bool, mut change: impl FnMut(&mut Raster)) {
        let picks = |clip: &Clip| {
            clip.layers
                .iter()
                .flat_map(|row| row.drawings.iter())
                .flat_map(|d| d.layers.iter())
                .any(|l| wants(&l.pixels))
        };
        let pictures = |clip: &mut Clip, change: &mut dyn FnMut(&mut Raster)| {
            for row in &mut clip.layers {
                for d in &mut row.drawings {
                    for l in &mut d.layers {
                        if wants(&l.pixels) {
                            change(&mut l.pixels);
                        }
                    }
                }
            }
        };
        for clip in &mut self.scenes {
            pictures(clip, &mut change);
        }
        if self.symbols.iter().any(|s| picks(&s.clip)) {
            for s in self.symbols.iter_mut() {
                if picks(&s.clip) {
                    pictures(&mut s.clip, &mut change);
                }
            }
        }
    }

    /// The bytes of picture tiles this project holds that `later` (the same project after a change)
    /// doesn't: what keeping this one as an undo step costs beside `later`. A layer gone in `later`
    /// counts whole; pictures shared count once.
    pub fn pixel_bytes_beyond(&self, later: &Project) -> u64 {
        let now: std::collections::HashMap<Id, &Raster> = later.drawing_layers().map(|l| (l.id, &l.pixels)).collect();
        let mut counted: Vec<&Raster> = Vec::new();
        let mut held = 0;
        for l in self.drawing_layers() {
            let pixels = &l.pixels;
            if now.get(&l.id).is_some_and(|n| n.shares_all(pixels)) || counted.iter().any(|c| c.shares_all(pixels)) {
                continue;
            }
            held += now.get(&l.id).map_or_else(|| pixels.painted_bytes(), |n| pixels.bytes_beyond(n));
            counted.push(pixels);
        }
        held
    }

    /// What drawing a frame of scene `scene` (or of a symbol clip) needs, to draw it away from the
    /// project: that scene alone (as the copy's only one), the symbol clips, the videos and the
    /// file's ids; its sounds, folders, guides and other scenes left out. Cheap: pictures share
    /// their tiles, videos their bytes, the symbol clips their list.
    pub fn frame_copy(&self, scene: usize) -> Project {
        Project {
            name: String::new(),
            width: self.width,
            height: self.height,
            scenes: self.scenes.get(scene).cloned().into_iter().collect(),
            symbols: self.symbols.clone(),
            sounds: Vec::new(),
            videos: self.videos.clone(),
            folders: Vec::new(),
            guides: None,
            plugin_data: PluginData::new(),
            file: self.file.clone(),
            next_id: self.next_id,
        }
    }

    /// A project with "Scene 1" holding "Layer 1" with one empty drawing at frame 1, over a white
    /// paper: a start for samples and tests to draw on.
    pub fn new(name: &str, width: u32, height: u32, fps: u32) -> Project {
        let mut p = Project::blank(name, width, height);
        let scene = p.new_scene("Scene 1", fps);
        p.scenes.push(scene);
        p
    }

    /// A new project as the app makes one: "Scene 1" holding "Layer 1" with no drawing yet (the
    /// first stroke makes one), over a white paper.
    pub fn create(name: &str, width: u32, height: u32, fps: u32) -> Project {
        let mut p = Project::blank(name, width, height);
        let scene = p.new_empty_scene("Scene 1", fps);
        p.scenes.push(scene);
        p
    }

    /// A new scene as the app makes one: "Layer 1" with no drawing yet, over a white paper.
    pub fn new_empty_scene(&mut self, name: &str, fps: u32) -> Clip {
        let mut scene = self.new_scene(name, fps);
        for row in &mut scene.layers {
            row.drawings.clear();
        }
        scene
    }

    /// A project with no scenes yet (to fill, as reading a file does).
    pub fn blank(name: &str, width: u32, height: u32) -> Project {
        Project {
            name: name.to_owned(),
            width: width.clamp(MIN_SIDE, MAX_SIDE),
            height: height.clamp(MIN_SIDE, MAX_SIDE),
            scenes: Vec::new(),
            symbols: Symbols::default(),
            sounds: Vec::new(),
            videos: Vec::new(),
            folders: Vec::new(),
            guides: None,
            plugin_data: PluginData::new(),
            file: FileIds::new(),
            next_id: 1,
        }
    }

    /// Symbol clip `id` as a project of its own, for exporting it: its clip the one scene, its
    /// canvas the project's, everything else (the other symbols, the sounds, videos and file ids)
    /// as they are.
    pub fn symbol_as_project(&self, id: Id) -> Option<Project> {
        let s = self.symbols.iter().find(|s| s.clip.id == id)?;
        Some(Project {
            name: self.name.clone(),
            width: s.width,
            height: s.height,
            scenes: vec![(*s.clip).clone()],
            symbols: self.symbols.clone(),
            sounds: self.sounds.clone(),
            videos: self.videos.clone(),
            folders: self.folders.clone(),
            guides: self.guides.clone(),
            plugin_data: self.plugin_data.clone(),
            file: self.file.clone(),
            next_id: self.next_id,
        })
    }

    /// The clip `id`, a scene or a symbol clip.
    pub fn any_clip(&self, id: Id) -> Option<&Clip> {
        self.scenes.iter().chain(self.symbols.iter().map(|s| &*s.clip)).find(|c| c.id == id)
    }

    /// A new id, unique in this project.
    pub fn new_id(&mut self) -> Id {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// A new scene with one layer holding one empty drawing at frame 1.
    pub fn new_scene(&mut self, name: &str, fps: u32) -> Clip {
        let layer = self.new_animation_layer("Layer 1");
        Clip {
            id: self.new_id(),
            name: name.to_owned(),
            fps: fps.clamp(MIN_FPS, MAX_FPS),
            layers: vec![layer],
            background: Rgba::WHITE,
            background_visible: true,
            background_infinite: false,
            background_in_symbols: false,
            paper: Default::default(),
            thumbnail_frame: 1,
            hierarchy: Default::default(),
            markers: Vec::new(),
            exact_fps: None,
        }
    }

    /// A new animation layer with one empty drawing at frame 1.
    pub fn new_animation_layer(&mut self, name: &str) -> AnimationLayer {
        let drawing = self.new_drawing(1, 1);
        AnimationLayer {
            id: self.new_id(),
            name: name.to_owned(),
            visible: true,
            locked: false,
            onion_skin: false,
            opacity: 1.0,
            fill_reference: false,
            alpha_lock: false,
            drawings: vec![drawing],
            effects: Vec::new(),
            groups: Vec::new(),
            masking: Masking::default(),
            blend: Blend::PassThrough,
            group: None,
            depth: 0,
            transform: Transform::default(),
            keyframes: Keyframes::default(),
            camera: None,
            sound: false,
            muted: false,
            video: None,
            parallax: crate::parallax::ParallaxLink::default(),
            transform_layer: None,
            followed: None,
        }
    }

    /// A new empty group of rows (Pass Through, open).
    pub fn new_row_group(&mut self, name: &str) -> AnimationLayer {
        let mut g = self.new_animation_layer(name);
        g.drawings.clear();
        g.group = Some(Group::default());
        g
    }

    /// A new sound row holding one piece of `sound` from frame `start` for `frames` frames.
    pub fn new_sound_row(&mut self, name: &str, sound: Id, start: u32, frames: u32) -> AnimationLayer {
        let mut row = self.new_animation_layer(name);
        row.sound = true;
        row.drawings = vec![self.new_sound_drawing(name, sound, start, frames)];
        row
    }

    /// A new drawing holding one piece of `sound` (from its start), from frame `start` for `frames`
    /// frames.
    pub fn new_sound_drawing(&mut self, name: &str, sound: Id, start: u32, frames: u32) -> Drawing {
        let mut d = self.new_drawing(start, frames);
        let mut piece = self.new_drawing_layer(name);
        piece.blend = blending::NORMAL;
        piece.audio = Some(AudioUse::new(sound));
        d.layers = vec![piece];
        d
    }

    /// A new camera row framing a canvas of `canvas` pixels: its resolution, its middle on the
    /// canvas's middle.
    pub fn new_camera_row(&mut self, canvas: (u32, u32)) -> AnimationLayer {
        let mut row = self.new_animation_layer(crate::camera::NAME);
        row.drawings.clear();
        let camera = Camera::new(canvas.0, canvas.1);
        row.transform = camera.placed_on(canvas);
        row.camera = Some(camera);
        row
    }

    /// A new empty drawing with one pixel layer.
    pub fn new_drawing(&mut self, start: u32, length: u32) -> Drawing {
        let layer = self.new_drawing_layer("Layer 1");
        Drawing { id: self.new_id(), start: start.max(1), length: length.max(1), layers: vec![layer] }
    }

    /// A new clear pixel layer the canvas's size.
    pub fn new_drawing_layer(&mut self, name: &str) -> DrawingLayer {
        DrawingLayer {
            id: self.new_id(),
            name: name.to_owned(),
            visible: true,
            locked: false,
            opacity: 1.0,
            fill_reference: false,
            alpha_lock: false,
            pixels: Raster::new(self.width, self.height),
            vector: None,
            keyframes: Keyframes::default(),
            effects: Vec::new(),
            transform: Transform::default(),
            groups: Vec::new(),
            masking: Masking::default(),
            blend: blending::NORMAL,
            group: None,
            depth: 0,
            symbol: None,
            path: None,
            text: None,
            audio: None,
            untyped: false,
        }
    }

    /// A new layer of no kind yet (what the Layers panel's + › Layer makes): an empty pixel layer
    /// that takes the kind of what is first put on it.
    pub fn new_untyped_layer(&mut self, name: &str) -> DrawingLayer {
        DrawingLayer { untyped: true, ..self.new_drawing_layer(name) }
    }

    /// A new empty group of layers (Pass Through, open), its pivot on the canvas's corner until it
    /// follows what it holds.
    pub fn new_layer_group(&mut self, name: &str) -> DrawingLayer {
        DrawingLayer {
            group: Some(Group::default()),
            blend: Blend::PassThrough,
            transform: Transform { pivot: Some(Vec2::ZERO), ..Transform::default() },
            ..self.new_drawing_layer(name)
        }
    }

    /// A new empty vector layer.
    pub fn new_vector_layer(&mut self, name: &str) -> DrawingLayer {
        DrawingLayer { vector: Some(VectorArt::default()), ..self.new_drawing_layer(name) }
    }

    /// A new path layer of `art`, drawn, its pivot on the canvas's corner until it follows its path.
    pub fn new_path_layer(&mut self, name: &str, art: PathArt) -> DrawingLayer {
        let mut l = DrawingLayer {
            path: Some(art),
            transform: Transform { pivot: Some(Vec2::ZERO), ..Transform::default() },
            ..self.new_drawing_layer(name)
        };
        l.redraw();
        l
    }

    /// A new text layer of `art`, laid out and drawn, its pivot on its origin (the box's top left).
    pub fn new_text_layer(&mut self, name: &str, art: TextArt) -> DrawingLayer {
        let mut l = DrawingLayer {
            text: Some(art),
            audio: None,
            transform: Transform { pivot: Some(Vec2::ZERO), ..Transform::default() },
            ..self.new_drawing_layer(name)
        };
        l.redraw();
        l
    }

    /// A copy of `drawing` with new ids (its pictures shared until either changes), its layers'
    /// transparency unlocked; its rigs bound to its layers bound to their copies instead.
    pub fn copy_drawing(&mut self, drawing: &Drawing) -> Drawing {
        let mut copy = drawing.clone();
        copy.id = self.new_id();
        let mut renamed = std::collections::HashMap::new();
        for layer in &mut copy.layers {
            let old = self.file.uuid(crate::projfile::Kind::Object, layer.id);
            layer.id = self.new_id();
            renamed.insert(old, self.file.uuid(crate::projfile::Kind::Object, layer.id));
            layer.alpha_lock = false;
            self.renew_effects(&mut layer.effects);
        }
        for layer in &mut copy.layers {
            crate::bones::rename_bindings(&mut layer.effects, &renamed);
        }
        copy
    }

    /// Gives copied effects new ids.
    pub fn renew_effects(&mut self, effects: &mut [Effect]) {
        for e in effects {
            e.id = self.new_id();
        }
    }

    /// A name like `base` + " N" not yet used by any of `taken`: the lowest N from 1.
    pub fn free_name<'a>(base: &str, taken: impl Iterator<Item = &'a str> + Clone) -> String {
        (1..10_000)
            .map(|n| format!("{base} {n}"))
            .find(|name| !taken.clone().any(|t| t == name))
            .unwrap_or_else(|| base.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The copy each frame of a symbol or an effect is made from shares the shapes of its vector layers:
    /// taking it costs the same however many points they have (every shape of every drawing was copied:
    /// 25 ms a frame played for ten rows of lines, the session held). One changed is its own from then
    /// on.
    #[test]
    fn a_frames_copy_shares_the_shapes_of_its_vector_layers() {
        use crate::vector::{VectorArt, VectorShape};
        let lines = |points: usize| {
            let mut p = Project::new("p", 256, 256, 24);
            let ring: Vec<Vec2> = (0..points)
                .map(|k| k as f32 * 0.05)
                .map(|a| Vec2::new(128.0 + 90.0 * a.cos(), 128.0 + 90.0 * a.sin()))
                .collect();
            p.scenes[0].layers[0].drawings = (1..=200)
                .map(|f| {
                    let mut d = p.new_drawing(f, 1);
                    let mut l = p.new_vector_layer("Lines");
                    let shapes: Vec<_> = (0..20)
                        .map(|_| VectorShape::filled(std::slice::from_ref(&ring), crate::colour::Rgba::BLACK))
                        .collect();
                    l.vector = Some(VectorArt { shapes: shapes.into() });
                    d.layers = vec![l];
                    d
                })
                .collect();
            p
        };
        let copied = |p: &Project| {
            let one = |_| {
                let t = std::time::Instant::now();
                drop(std::hint::black_box(p.frame_copy(0)));
                t.elapsed().as_secs_f64() * 1000.0
            };
            (0..9).map(one).fold(f64::INFINITY, f64::min)
        };
        let (few, many) = (lines(3), lines(120));
        let (least, most) = (copied(&few), copied(&many));
        println!("a copy of 200 drawings of 20 shapes: {least:.3} ms with 3 points each, {most:.3} ms with 120");
        let of = |p: &Project| p.scenes[0].layers[0].drawings[7].layers[0].vector.clone().unwrap().shapes;
        let mut copy = many.frame_copy(0);
        assert_eq!(of(&copy).as_ptr(), of(&many).as_ptr(), "shared");
        assert!(most < least * 2.0 + 0.2, "{most:.3} ms against {least:.3} ms");
        // changed in the copy: the copy's alone
        copy.scenes[0].layers[0].drawings[7].layers[0].vector.as_mut().unwrap().shapes.pop();
        assert_eq!((of(&copy).len(), of(&many).len()), (19, 20));
    }

    #[test]
    fn a_kept_state_costs_the_tiles_a_change_replaced_and_the_layers_it_took_away() {
        use crate::raster::TILE_BYTES;
        let tile = TILE_BYTES as u64;
        let mut p = Project::new("p", 256, 256, 24);
        // four tiles painted on the first layer, and a second layer sharing them all
        for (tx, ty) in [(0, 0), (1, 0), (2, 1), (3, 3)] {
            p.scenes[0].layers[0].drawings[0].layers[0].pixels.tile_mut(tx, ty).unwrap().px[0] = 9;
        }
        let mut copy = p.scenes[0].layers[0].drawings[0].layers[0].clone();
        copy.id = p.new_id();
        p.scenes[0].layers[0].drawings[0].layers.push(copy);
        assert_eq!(p.pixel_bytes_beyond(&p.clone()), 0);
        // a tile changed on the first: that tile alone (the second layer still shares it)
        let mut later = p.clone();
        later.scenes[0].layers[0].drawings[0].layers[0].pixels.tile_mut(1, 0).unwrap().px[0] = 1;
        assert_eq!(p.pixel_bytes_beyond(&later), tile);
        // a new tile painted where there was none: nothing kept beyond
        let mut later = p.clone();
        later.scenes[0].layers[0].drawings[0].layers[0].pixels.tile_mut(0, 3).unwrap().px[0] = 1;
        assert_eq!(p.pixel_bytes_beyond(&later), 0);
        // both layers taken away: their shared tiles once
        let mut later = p.clone();
        later.scenes[0].layers[0].drawings[0].layers.clear();
        assert_eq!(p.pixel_bytes_beyond(&later), 4 * tile);
        // the picture cropped to a new size, keeping two of its tiles
        let mut later = p.clone();
        let old = later.scenes[0].layers[0].drawings[0].layers[0].pixels.clone();
        let mut cropped = Raster::new(128, 128);
        for (tx, ty) in [(0, 0), (1, 0)] {
            cropped.set_tile(tx, ty, old.tile(tx, ty));
        }
        later.scenes[0].layers[0].drawings[0].layers[0].pixels = cropped;
        later.scenes[0].layers[0].drawings[0].layers.truncate(1);
        assert_eq!(p.pixel_bytes_beyond(&later), 2 * tile);
    }

    #[test]
    fn changing_pictures_reaches_only_the_symbol_clips_holding_one_picked() {
        // two clips in the Library, each with a painted picture, shared by a copy of the project
        let mut p = Project::new("p", 64, 64, 24);
        for name in ["A", "B"] {
            let mut row = p.new_animation_layer("Layer 1");
            row.drawings[0].layers[0].pixels.tile_mut(0, 0).unwrap().px[0] = 9;
            p.new_symbol(name, (64, 64), 24, vec![row]);
        }
        let picture = |p: &Project, k: usize| p.symbols[k].clip.layers[0].drawings[0].layers[0].pixels.stamp();
        let (a, b) = (picture(&p, 0), picture(&p, 1));
        assert_ne!(a, b);
        let mut older = p.clone();
        assert!(older.symbols.iter().zip(p.symbols.iter()).all(|(o, n)| o.clip.shares(&n.clip)));
        // A's picture changed: A copied, B still the one clip both hold
        let mut changed = 0;
        older.change_pictures(
            |r| r.stamp() == a,
            |r| {
                r.tile_mut(0, 0).unwrap().px[1] = 1;
                changed += 1;
            },
        );
        assert_eq!(changed, 1);
        assert!(!older.symbols[0].clip.shares(&p.symbols[0].clip));
        assert!(older.symbols[1].clip.shares(&p.symbols[1].clip));
        assert_eq!(picture(&older, 1), b);
        assert_ne!(picture(&older, 0), a);
        // nothing picked: no clip reached
        let other = p.clone();
        let mut untouched = p.clone();
        let mut reached = 0;
        untouched.change_pictures(|_| false, |_| reached += 1);
        assert_eq!(reached, 0);
        assert!(untouched.symbols.iter().zip(other.symbols.iter()).all(|(o, n)| o.clip.shares(&n.clip)));
    }

    fn square_path() -> PathArt {
        let s = crate::vector::path::Subpath::polygon(&[
            Vec2::new(10.0, 10.0),
            Vec2::new(30.0, 10.0),
            Vec2::new(30.0, 30.0),
            Vec2::new(10.0, 30.0),
        ]);
        let shape = crate::vector::VectorShape {
            subpaths: vec![s],
            fill: crate::vector::Paint::Colour(Rgba::BLACK),
            ..crate::vector::VectorShape::default()
        };
        PathArt { shape, ..PathArt::default() }
    }

    #[test]
    fn a_group_of_path_layers_only_is_a_vector_group() {
        let mut p = Project::new("x", 64, 64, 24);
        let mut group = p.new_layer_group("Layer 2");
        group.depth = 0;
        let mut a = p.new_path_layer("Shape 1", square_path());
        let mut b = p.new_path_layer("Shape 2", square_path());
        a.depth = 1;
        b.depth = 1;
        let mut d = Drawing { id: 1, start: 1, length: 1, layers: vec![group.clone(), a.clone(), b.clone()] };
        assert!(d.is_vector_group(0));
        assert!(!d.is_vector_group(1));
        assert!(a.is_path() && !a.is_pixel() && a.content_bounds() == a.shapes().unwrap().bounds());
        assert_eq!(a.pixels.pixel(20, 20), [0, 0, 0, 255]);
        // a pixel layer inside makes it a plain group; so does a group, and so does nothing
        let mut px = p.new_drawing_layer("Ink");
        px.depth = 1;
        d.layers.push(px.clone());
        assert!(!d.is_vector_group(0));
        let mut inner = p.new_layer_group("Inner");
        inner.depth = 1;
        let mut deeper = b.clone();
        deeper.depth = 2;
        d.layers = vec![group.clone(), a.clone(), inner, deeper];
        assert!(!d.is_vector_group(0));
        d.layers = vec![group];
        assert!(!d.is_vector_group(0));
    }

    #[test]
    fn a_keyed_path_layer_draws_the_frame_shown() {
        use crate::keyframes::KeyValue;
        use crate::vector::path_layer::STROKE_WIDTH;
        let mut p = Project::new("x", 64, 64, 24);
        let mut art = square_path();
        art.shape.fill = crate::vector::Paint::None;
        art.shape.stroke = crate::vector::Paint::Colour(Rgba::BLACK);
        art.shape.stroke_width = 2.0;
        let mut l = p.new_path_layer("Shape 1", art);
        assert!(!l.show_at(4), "no keys: nothing to draw again");
        let e = crate::easing::Easing::default();
        let c = l.keyframes.channel_mut(STROKE_WIDTH, crate::keyframes::FLOAT).unwrap();
        c.set(0, KeyValue::Float(2.0), &e);
        c.set(10, KeyValue::Float(10.0), &e);
        assert_eq!(l.pixels.pixel(20, 14), [0, 0, 0, 0]);
        assert!(l.show_at(10));
        assert_eq!(l.pixels.pixel(20, 14), [0, 0, 0, 255]);
        assert!(!l.show_at(10), "drawn for that frame already");
        // a change redraws at the frame shown
        l.path.as_mut().unwrap().shape.stroke = crate::vector::Paint::Colour(Rgba::WHITE);
        l.redraw();
        assert_eq!(l.pixels.pixel(20, 14), [255, 255, 255, 255]);
    }

    #[test]
    fn a_new_project_has_one_scene_one_layer_and_one_drawing() {
        let p = Project::new("Unnamed", 1920, 1080, 24);
        assert_eq!(p.scenes.len(), 1);
        let clip = &p.scenes[0];
        assert_eq!((clip.name.as_str(), clip.fps, clip.length()), ("Scene 1", 24, 1));
        assert_eq!(clip.layers.len(), 1);
        assert_eq!(clip.layers[0].name, "Layer 1");
        let d = &clip.layers[0].drawings[0];
        assert_eq!((d.start, d.length, d.end()), (1, 1, 1));
        assert_eq!(d.layers[0].pixels.width(), 1920);
        assert!(d.is_clear());
        assert_eq!(clip.background, Rgba::WHITE);
    }

    #[test]
    fn a_project_as_the_app_makes_it_has_no_drawing_until_one_is_drawn() {
        // the reference's new scene row is written `"dr":[]`: an empty frame 1, nothing to delete
        let p = Project::create("Unnamed", 1920, 1080, 24);
        assert_eq!(p.scenes.len(), 1);
        let clip = &p.scenes[0];
        assert_eq!((clip.name.as_str(), clip.fps, clip.length()), ("Scene 1", 24, 1));
        assert_eq!(clip.layers.len(), 1);
        assert_eq!(clip.layers[0].name, "Layer 1");
        assert!(clip.layers[0].drawings.is_empty());
        assert_eq!((clip.background, clip.background_visible), (Rgba::WHITE, true));
        assert_eq!((p.width, p.height), (1920, 1080));
        // a new scene the same; its rate kept in range
        let mut p = Project::create("x", 8, 8, 24);
        let s = p.new_empty_scene("Scene 2", 500);
        assert_eq!((s.name.as_str(), s.fps, s.layers.len()), ("Scene 2", 60, 1));
        assert!(s.layers[0].drawings.is_empty());
        // written and read back, still none
        let bytes = crate::projfile::write(&p, &crate::projfile::EditState::default(), 0).expect("written");
        let back = crate::projfile::read(&bytes).expect("read").project;
        assert_eq!(back.scenes[0].layers.len(), 1);
        assert!(back.scenes[0].layers[0].drawings.is_empty());
    }

    #[test]
    fn sizes_and_rates_are_kept_in_range_and_ids_unique() {
        let mut p = Project::new("x", 0, 99_999, 500);
        assert_eq!((p.width, p.height, p.scenes[0].fps), (1, 4096, 60));
        let (a, b) = (p.new_id(), p.new_id());
        assert_ne!(a, b);
        let d = p.new_drawing(3, 2);
        let copy = p.copy_drawing(&d);
        assert_ne!(copy.id, d.id);
        assert_ne!(copy.layers[0].id, d.layers[0].id);
        assert_eq!(copy.layers[0].pixels, d.layers[0].pixels);
    }

    #[test]
    fn a_layer_from_a_canvas_of_another_size_keeps_its_paint_where_it_was() {
        let mut p = Project::new("x", 8, 8, 24);
        let mut l = p.new_drawing_layer("A");
        l.pixels.paste(6, 1, 1, 1, &[255, 0, 0, 255]);
        l.fit_canvas(16, 4);
        assert_eq!((l.pixels.width(), l.pixels.height()), (16, 4));
        assert_eq!(l.pixels.pixel(6, 1), [255, 0, 0, 255]);
        // the same size: nothing to do; smaller: what falls off is left out
        let before = l.pixels.clone();
        l.fit_canvas(16, 4);
        assert_eq!(l.pixels, before);
        l.fit_canvas(4, 4);
        assert!(l.pixels.is_clear());
    }

    #[test]
    fn layers_and_rows_move_to_their_new_place() {
        let mut p = Project::new("x", 8, 8, 24);
        let mut d = p.new_drawing(1, 1);
        d.layers = ["A", "B", "C", "D"].iter().map(|n| p.new_drawing_layer(n)).collect();
        let order = |d: &Drawing| d.layers.iter().map(|l| l.name.clone()).collect::<Vec<_>>();
        // down past two, then the bottom one up to the top
        assert!(d.move_layer(0, 2));
        assert_eq!(order(&d), ["B", "C", "A", "D"]);
        assert!(d.move_layer(3, 0));
        assert_eq!(order(&d), ["D", "B", "C", "A"]);
        // to where it is, or outside the list: nothing moves
        assert!(!d.move_layer(1, 1));
        assert!(!d.move_layer(4, 0));
        assert!(!d.move_layer(0, 4));
        assert_eq!(order(&d), ["D", "B", "C", "A"]);
        // a row takes its drawings along
        let second = p.new_animation_layer("Layer 2");
        let clip = &mut p.scenes[0];
        clip.layers.insert(0, second);
        let ids: Vec<Id> = clip.layers.iter().map(|r| r.drawings[0].id).collect();
        assert!(clip.move_row(0, 1));
        assert_eq!((clip.layers[0].name.as_str(), clip.layers[1].name.as_str()), ("Layer 1", "Layer 2"));
        assert_eq!((clip.layers[0].drawings[0].id, clip.layers[1].drawings[0].id), (ids[1], ids[0]));
    }

    #[test]
    fn a_group_s_box_takes_in_each_layer_it_holds_in_its_own_space() {
        let mut p = Project::new("x", 200, 100, 24);
        let mut d = p.new_drawing(1, 1);
        let mut g = p.new_layer_group("Group");
        g.transform = Transform { position: Vec2::new(10.0, 0.0), pivot: Some(Vec2::ZERO), ..Transform::default() };
        let mut a = p.new_drawing_layer("A");
        a.depth = 1;
        a.pixels.paste(0, 0, 10, 10, &[0, 0, 0, 255].repeat(100));
        // B hidden and turned a quarter about its corner: its box counts, turned
        let mut b = DrawingLayer { visible: false, depth: 1, ..a.clone() };
        b.transform = Transform {
            position: Vec2::new(50.0, 50.0),
            rotation: std::f32::consts::FRAC_PI_2,
            pivot: Some(Vec2::ZERO),
            ..Transform::default()
        };
        let c = p.new_drawing_layer("C");
        d.layers = vec![g, a, b, c];
        d.settle_groups();
        let content = |l: &DrawingLayer| l.pixels.painted_bounds();
        let r = d.group_bounds(0, 0, 24, false, content).unwrap();
        let close = |x: [f32; 4], y: [f32; 4]| x.iter().zip(y).all(|(a, b)| (a - b).abs() < 1e-4);
        assert!(close(r, [0.0, 0.0, 50.0, 60.0]), "{r:?}");
        // nothing drawn in it: none; not a group: none
        assert!(d.group_bounds(3, 0, 24, false, content).is_none());
        d.layers.truncate(1);
        assert!(d.group_bounds(0, 0, 24, false, content).is_none());
        // a group of rows: its rows' drawings on the frame
        let mut rows = p.new_row_group("Group");
        rows.transform = Transform::still_at(Vec2::new(100.0, 50.0));
        let mut row = p.new_animation_layer("Layer 2");
        row.depth = 1;
        row.drawings[0].layers[0].pixels.paste(20, 30, 10, 10, &[0, 0, 0, 255].repeat(100));
        let clip = &mut p.scenes[0];
        clip.layers.splice(0..0, [rows, row]);
        clip.settle_groups();
        assert_eq!(
            clip.row_group_bounds(0, 1, false, |_, l| l.pixels.painted_bounds()),
            Some([20.0, 30.0, 30.0, 40.0])
        );
        assert_eq!(clip.row_group_bounds(0, 2, false, |_, l| l.pixels.painted_bounds()), None);
    }

    #[test]
    fn free_names_count_up() {
        let taken = ["Layer 1", "Layer 3"];
        assert_eq!(Project::free_name("Layer", taken.iter().copied()), "Layer 2");
    }
}
