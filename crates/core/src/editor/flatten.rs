//! Layers and rows turned into pixels and merged: the Layers panel's Rasterize (a vector layer or a
//! group made one pixel layer in its place), Merge Down and Merge All Visible, and the row menu's
//! Rasterize (the rows drawn frame by frame onto a new row above them, which are then hidden). Each
//! is one undo step.
//!
//! What they make is a new layer (or row) with a new id: drawn as the canvas shows what it is made
//! of, at full opacity in Normal, its transform left plain (what the old ones' did drawn in) and its
//! pivot on its middle, with no keys, no fill reference and its transparency unlocked; it takes the
//! name, visibility, lock and mask switches of the layer it stands for. Plain vector and path layers
//! merge as shapes: into a vector layer, two path layers of one style into one path layer, two vector
//! groups into one group, and Merge All Visible's path layers in groups that can't become a vector
//! layer into a new group of path layers.

use crate::editor::Step;
use tooncraft_engine::flatten::{
    layers_picture, loose_paths, merged_path, merged_shapes, plain_path, plain_shapes, plain_vector_entry,
    plain_vector_group, rows_picture, same_path_style,
};
use tooncraft_engine::geom::Affine;
use tooncraft_engine::groups::{Group, block_end, shown};
use tooncraft_engine::mask::Masking;
use tooncraft_engine::project::{AnimationLayer, Clip, Drawing, DrawingLayer, Id, Project};
use tooncraft_engine::raster::Raster;
use tooncraft_engine::transform::Transform;
use tooncraft_engine::transform::{is_identity, parents_at, place};
use tooncraft_engine::vector::VectorArt;
use tooncraft_engine::vector::path_layer::PathArt;

use super::groups::{LockedGroup, Refused};
use super::reorder::LayerList;
use super::{Editor, merges_down};

/// The most frames the row menu's Rasterize draws (a guard against a group of rows reaching far
/// past anything drawn).
const MOST_FRAMES: u32 = 10_000;

/// The row menu's Rasterize under way (see [`Editor::rows_to_rasterize`]): the project as it was
/// asked for (its pictures shared, not copied), and what of it is drawn.
#[derive(Debug)]
pub(crate) struct RowsWork {
    project: Project,
    scene: usize,
    open: Option<Id>,
    /// The topmost rows drawn, each with what is in it, and every row of the clip then.
    tops: Vec<usize>,
    ids: Vec<Id>,
    /// The first and the last frame drawn.
    frames: (u32, u32),
    fps: u32,
    size: (u32, u32),
    cap: Option<u32>,
}

/// One frame of it drawn: its picture, and its layer's transform (the pivot on its middle).
#[derive(Debug)]
pub(crate) struct DrawnFrame {
    frame: u32,
    pixels: Raster,
    transform: Transform,
}

impl RowsWork {
    /// How many frames it draws.
    pub fn frames(&self) -> u32 {
        self.frames.1 - self.frames.0 + 1
    }

    #[cfg(test)]
    pub fn width(&self) -> u32 {
        self.size.0
    }

    /// The clip its frames are drawn from, and whether what it draws shows a symbol or a video. The
    /// rows it doesn't draw keep their drawings (a group's loop reaches to the last of them), but
    /// nothing in them is made for each frame.
    fn drawn_clip(&self) -> Option<(Clip, bool)> {
        let mut clip = super::open_clip_of(&self.project, self.scene, self.open)?.clone();
        let mut own = vec![false; clip.layers.len()];
        for &k in &self.tops {
            own.get_mut(k..block_end(&clip.layers, k))?.fill(true);
        }
        let mut told = false;
        for (row, own) in clip.layers.iter_mut().zip(own) {
            if own {
                told |= row.is_video() || row.drawings.iter().flat_map(|d| &d.layers).any(DrawingLayer::is_symbol);
                continue;
            }
            row.video = None;
            for l in row.drawings.iter_mut().flat_map(|d| &mut d.layers) {
                (l.symbol, l.path, l.text) = (None, None, None);
            }
        }
        Some((clip, told))
    }

    /// Every frame drawn, `go_on` asked before each how far it is (0 to 1): none once it says no.
    pub fn draw(&self, mut go_on: impl FnMut(f32) -> bool) -> Option<Vec<DrawnFrame>> {
        let (project, tops) = (&self.project, &self.tops);
        // symbols show the frames of their clips each frame shows
        let (clip, symbols) = self.drawn_clip()?;
        let clip = &clip;
        let parents = &clip.layers.get(*tops.iter().min()?)?.groups;
        fn blocks<'a>(clip: &'a Clip, tops: &[usize]) -> Vec<&'a [AnimationLayer]> {
            tops.iter().filter_map(|&k| clip.layers.get(k..block_end(&clip.layers, k))).collect()
        }
        let picture =
            |clip: &Clip, f: u32| rows_picture(&blocks(clip, tops), &project.file, f, self.fps, self.size, self.cap);
        // (a layer of a project of its own: the pivot its picture gives it)
        let plain = Project::new("", 1, 1, 1).new_drawing_layer("");
        let mut drawn = Vec::new();
        for frame in self.frames.0..=self.frames.1 {
            if !go_on(drawn.len() as f32 / self.frames() as f32) {
                return None;
            }
            let shown = if symbols {
                picture(&project.with_symbols_at(clip, frame, self.size), frame)
            } else {
                picture(clip, frame)
            };
            let pixels = into_space(shown, parents_at(parents, i64::from(frame) - 1));
            let mut layer = DrawingLayer { pixels, ..plain.clone() };
            layer.settle_pivot();
            drawn.push(DrawnFrame { frame, pixels: layer.pixels, transform: layer.transform });
        }
        Some(drawn)
    }
}

/// A new layer standing for `like` (its name, visibility, lock and mask switches, beside it): a
/// vector layer of `art`, or else a pixel layer of `pixels`; its pivot on its middle.
pub(super) fn made_like(p: &mut Project, like: &DrawingLayer, art: Option<VectorArt>, pixels: Raster) -> DrawingLayer {
    let mut l = match art {
        Some(art) => {
            let mut l = p.new_vector_layer(&like.name);
            l.vector = Some(art);
            l.redraw();
            l
        }
        None => DrawingLayer { pixels, ..p.new_drawing_layer(&like.name) },
    };
    l.visible = like.visible;
    l.locked = like.locked;
    l.masking = like.masking;
    l.depth = like.depth;
    l.settle_pivot();
    l
}

/// A new path layer of `art` standing for `like` (as [`made_like`]), placed where its path is (its
/// pivot on the path's middle).
fn path_like(p: &mut Project, like: &DrawingLayer, name: &str, art: PathArt) -> DrawingLayer {
    let mut l = p.new_path_layer(name, art);
    l.visible = like.visible;
    l.locked = like.locked;
    l.masking = like.masking;
    l.depth = like.depth;
    if let Some(c) = l.content_centre() {
        l.transform = Transform::still_at(c);
    }
    l
}

/// A new folded group standing for `like` (as [`made_like`]: Pass Through at full opacity),
/// holding `children` (top first; their depths as they are, one under it).
fn group_like(p: &mut Project, like: &DrawingLayer, children: Vec<DrawingLayer>) -> Vec<DrawingLayer> {
    let mut g = p.new_layer_group(&like.name);
    g.visible = like.visible;
    g.locked = like.locked;
    g.masking = like.masking;
    g.depth = like.depth;
    g.group = Some(Group { collapsed: true, ..Group::default() });
    std::iter::once(g).chain(children).collect()
}

/// The first and last frames `block` (a row, or a group of rows with what is in it) shows on: a
/// group's own bounds where it has them, else those of the drawings in it; none when it has none.
fn span_of(block: &[AnimationLayer]) -> Option<(u32, u32)> {
    let drawings = || block.iter().flat_map(|r| &r.drawings);
    let first = drawings().map(|d| d.start).min();
    let last = drawings().map(Drawing::end).max();
    match block.first()?.group {
        Some(g) => Some((g.start.or(first)?, g.end.or(last)?)),
        None => Some((first?, last?)),
    }
}

/// Layer `l` of `run` (a child of one of two vector groups merged) standing alone where it shows in
/// the space round the groups: a vector layer's shapes, or a path layer's path, corners and trims
/// at the frame, its own and its group's transforms drawn in (its keys left behind); its name,
/// switches and depth kept.
fn baked_child(p: &mut Project, run: &[DrawingLayer], l: &DrawingLayer, local: i64, fps: u32) -> Option<DrawingLayer> {
    let base = run.iter().map(|l| l.depth).min().unwrap_or(0);
    let m = tooncraft_engine::flatten::in_run(l, base, local, fps);
    let mut made = if let Some(art) = l.vector.as_ref() {
        let mut v = p.new_vector_layer(&l.name);
        v.vector = Some(art.mapped(m));
        v.redraw();
        v.settle_pivot();
        v
    } else {
        let path = l.path.as_ref()?;
        let (shape, corners, start_trim, end_trim) = path.keyed_at(&l.keyframes, local);
        let art = PathArt { shape: shape.mapped(m), corners, start_trim, end_trim, ..PathArt::default() };
        let mut n = p.new_path_layer(&l.name, art);
        if let Some(c) = n.content_centre() {
            n.transform = Transform::still_at(c);
        }
        n
    };
    made.visible = l.visible;
    made.locked = l.locked;
    made.masking = l.masking;
    made.depth = l.depth;
    Some(made)
}

/// `pixels` (a picture where things show on the canvas) brought into the space `parent` maps onto
/// the canvas.
fn into_space(pixels: Raster, parent: Affine) -> Raster {
    match parent.inverse() {
        Some(back) if !is_identity(parent) => place(&pixels, back, pixels.width(), pixels.height(), false),
        _ => pixels,
    }
}

impl Editor {
    /// Effects as the canvas shows them: worked on within the quality's size, none while hidden.
    pub(super) fn shown_cap(&self) -> Option<u32> {
        self.effects_enabled.then(|| tooncraft_engine::effects::render::cap(self.effect_quality))
    }

    /// The current frame counted from 0 at the current drawing's first.
    pub(super) fn frame_in_drawing(&self) -> u32 {
        self.local_frame().and_then(|f| u32::try_from(f).ok()).unwrap_or(0)
    }

    /// Refuses an edit adding a layer to the selected row's drawing when the row is locked or
    /// hidden: the alert asks to unlock (or show) it. Whether it was refused.
    pub(super) fn refuse_row_edit(&mut self) -> bool {
        let Some(row) = self.clip().and_then(|c| c.layers.get(self.layer)) else { return false };
        let why = match (row.locked, row.visible) {
            (true, _) => Refused::Locked,
            (false, false) => Refused::Hidden,
            _ => return false,
        };
        self.locked_prompt = Some(LockedGroup { list: LayerList::Rows, id: row.id, why });
        self.changed();
        true
    }

    /// Refuses an edit of layer `index` of the current drawing when it is locked or hidden (its own
    /// switches): the alert asks to unlock (or show) it. Whether it was refused.
    pub(super) fn refuse_layer_edit(&mut self, index: usize) -> bool {
        let Some(l) = self.current_drawing().and_then(|d| d.layers.get(index)) else { return false };
        let why = match (l.locked, l.visible) {
            (true, _) => Refused::Locked,
            (false, false) => Refused::Hidden,
            _ => return false,
        };
        self.locked_prompt = Some(LockedGroup { list: LayerList::DrawingLayers, id: l.id, why });
        self.changed();
        true
    }

    /// Whether layer `index`'s menu offers Rasterize: every layer but a pixel layer.
    pub fn can_rasterize_layer(&self, index: usize) -> bool {
        self.current_drawing().and_then(|d| d.layers.get(index)).is_some_and(|l| !l.is_pixel() || l.is_untyped())
    }

    /// Rasterize: layer `index` (a vector layer, or a group with what is in it) made one pixel layer
    /// in its place, drawn as it shows at the current frame (its opacity, transform and keys drawn
    /// in, its mode lost over nothing; a group's layers each with their effects), its own effects
    /// moved onto the new layer, which is selected. A locked or hidden layer, or a locked or hidden
    /// row, asks to be unlocked (or shown) instead.
    pub fn rasterize_layer(&mut self, index: usize) -> bool {
        if !self.can_rasterize_layer(index) || self.refuse_layer_edit(index) || self.refuse_row_edit() {
            return false;
        }
        // a layer of no kind yet becomes a pixel layer as it is
        if self.current_drawing().and_then(|d| d.layers.get(index)).is_some_and(|l| l.is_untyped()) {
            return self.step(Step::Rasterized, |e| {
                let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(index)) else { return false };
                l.untyped = false;
                e.drawing_layer = index;
                true
            });
        }
        let (local, fps, size, cap) = (self.frame_in_drawing(), self.fps(), self.canvas_size(), self.shown_cap());
        self.step(Step::Rasterized, |e| {
            let Some(d) = e.current_drawing() else { return false };
            let end = block_end(&d.layers, index);
            let Some(mut run) = d.layers.get(index..end).map(<[_]>::to_vec) else { return false };
            let Some(old) = run.first_mut() else { return false };
            // its own effects go on working on the new layer, not drawn into it
            let mut effects = std::mem::take(&mut old.effects);
            let like = old.clone();
            let pixels = layers_picture(&run, &e.project.file, local, fps, size, cap);
            let mut made = made_like(&mut e.project, &like, None, pixels);
            e.project.renew_effects(&mut effects);
            made.effects = effects;
            let Some(d) = e.current_drawing_mut() else { return false };
            d.layers.splice(index..end, [made]);
            e.drawing_layer = index;
            e.clear_secondary_in_step()
        })
    }

    /// Whether Merge All Visible is offered: the Layers panel lists two rows or more, and the
    /// drawing has other than one layer at its top level, or its one is a group.
    pub fn can_merge_all_visible(&self) -> bool {
        let Some(d) = self.current_drawing() else { return false };
        let tops: Vec<&DrawingLayer> = d.layers.iter().filter(|l| l.depth == 0).collect();
        shown(&d.layers).len() >= 2 && (tops.len() != 1 || tops.iter().all(|l| l.is_group()))
    }

    /// Merge All Visible from layer `index`'s menu: every visible layer at the current drawing's
    /// top level (a group with what is in it) drawn as it shows into one new layer right under
    /// layer `index`, beside it, standing for it (its name and switches): a vector layer of all
    /// their shapes when every one of them is a plain vector or path layer or a vector group that
    /// can become a vector layer; when one of those groups can't and no vector layer is among them,
    /// a new folded group of their path layers (each placed where it showed, its corners and trims
    /// kept); else a pixel layer. What was merged stays as it was. What is made is selected. A
    /// locked or hidden row asks to be unlocked (or shown) instead.
    pub fn merge_all_visible(&mut self, index: usize) -> bool {
        if !self.can_merge_all_visible() || self.refuse_row_edit() {
            return false;
        }
        let (local, fps, size, cap) = (self.frame_in_drawing(), self.fps(), self.canvas_size(), self.shown_cap());
        self.step(Step::VisibleMerged, |e| {
            let Some(d) = e.current_drawing() else { return false };
            let Some(like) = d.layers.get(index).cloned() else { return false };
            // each visible entry at the top: a plain vector or path layer, a vector group (one that
            // can become a vector layer, or not), or anything else, which makes it pixels
            let (mut run, mut pixels_only, mut every_group_converts, mut vector_layer) =
                (Vec::new(), false, true, false);
            let mut i = 0;
            while let Some(l) = d.layers.get(i) {
                let end = block_end(&d.layers, i).max(i + 1);
                if l.visible {
                    let entry = d.layers.get(i..end).unwrap_or_default();
                    run.extend_from_slice(entry);
                    vector_layer |= entry.iter().any(DrawingLayer::is_vector);
                    if l.is_group() && plain_vector_group(&d.layers, i) {
                        every_group_converts &= plain_vector_entry(&d.layers, i);
                    } else if l.is_group() || !plain_shapes(l) {
                        pixels_only = true;
                    }
                }
                i = end;
            }
            // made in the space of the group the layer is in; as pixels, the whole drawing as it
            // shows (a hidden layer still masks what is over it)
            let parent = parents_at(&like.groups, i64::from(local));
            let local = i64::from(local);
            let made: Vec<DrawingLayer> = match (pixels_only, every_group_converts, vector_layer, parent.inverse()) {
                (false, true, _, Some(back)) => {
                    vec![made_like(
                        &mut e.project,
                        &like,
                        Some(merged_shapes(&run, local, fps).mapped(back)),
                        Raster::new(1, 1),
                    )]
                }
                (false, false, false, Some(back)) => {
                    let paths: Vec<DrawingLayer> = loose_paths(&run, local, fps)
                        .into_iter()
                        .map(|(name, art)| {
                            let art = PathArt { shape: art.shape.mapped(back), ..art };
                            let mut l = path_like(&mut e.project, &like, &name, art);
                            (l.visible, l.locked, l.masking, l.depth) =
                                (true, false, Masking::default(), like.depth + 1);
                            l
                        })
                        .collect();
                    group_like(&mut e.project, &like, paths)
                }
                _ => {
                    let pixels =
                        into_space(layers_picture(&d.layers, &e.project.file, local as u32, fps, size, cap), parent);
                    vec![made_like(&mut e.project, &like, None, pixels)]
                }
            };
            let Some(d) = e.current_drawing_mut() else { return false };
            let at = block_end(&d.layers, index).min(d.layers.len());
            d.layers.splice(at..at, made);
            d.settle_groups();
            e.drawing_layer = at;
            e.clear_secondary_in_step()
        })
    }

    /// Merge Down: layer `index` and the one under it drawn as they show (the upper masked by the
    /// lower when it is) into one new layer in their place, standing for the lower one (its name and
    /// switches): a vector layer of both's shapes when both are plain vector or path layers (one
    /// path layer when both are plain path layers of one style); two vector groups one group of what
    /// both held (the upper's on top; placed where they showed when either group was moved); else a
    /// pixel layer (a group drawn whole, as it shows). What is made is selected. A locked or hidden row asks to be unlocked (or shown)
    /// instead.
    pub fn merge_down(&mut self, index: usize) -> bool {
        if !self.current_drawing().is_some_and(|d| merges_down(&d.layers, index)) || self.refuse_row_edit() {
            return false;
        }
        let (local, fps, size, cap) = (self.frame_in_drawing(), self.fps(), self.canvas_size(), self.shown_cap());
        self.step(Step::MergedDown, |e| {
            let Some(d) = e.current_drawing() else { return false };
            let lower_at = block_end(&d.layers, index);
            let end = block_end(&d.layers, lower_at);
            let Some(run) = d.layers.get(index..end).map(<[_]>::to_vec) else { return false };
            let (Some(upper), Some(like)) = (d.layers.get(index).cloned(), d.layers.get(lower_at).cloned()) else {
                return false;
            };
            let local_i = i64::from(local);
            let vector_groups = tooncraft_engine::flatten::plain_vector_group(&d.layers, index)
                && tooncraft_engine::flatten::plain_vector_group(&d.layers, lower_at);
            let made: Vec<DrawingLayer> = if vector_groups {
                // two vector groups: what both held, as it is when neither was moved
                let moved = |g: &DrawingLayer| {
                    !g.transform_at(local_i, fps, true).is_identity()
                        || tooncraft_engine::transform::has_keys(&g.keyframes)
                };
                let children: Vec<DrawingLayer> = if moved(&upper) || moved(&like) {
                    run.iter()
                        .enumerate()
                        .filter(|(i, l)| *i != 0 && *i != lower_at - index && !l.is_group())
                        .filter_map(|(_, l)| baked_child(&mut e.project, &run, l, local_i, fps))
                        .collect()
                } else {
                    run.iter().filter(|l| l.id != upper.id && l.id != like.id).cloned().collect()
                };
                group_like(&mut e.project, &like, children)
            } else if plain_path(&upper) && plain_path(&like) && same_path_style(&upper, &like) {
                let Some(art) = merged_path(&upper, &like, local_i, fps) else { return false };
                vec![path_like(&mut e.project, &like, &like.name, art)]
            } else if plain_shapes(&upper) && plain_shapes(&like) {
                vec![made_like(&mut e.project, &like, Some(merged_shapes(&run, local_i, fps)), Raster::new(1, 1))]
            } else {
                let pixels = layers_picture(&run, &e.project.file, local, fps, size, cap);
                vec![made_like(&mut e.project, &like, None, pixels)]
            };
            let Some(d) = e.current_drawing_mut() else { return false };
            d.layers.splice(index..end, made);
            d.settle_groups();
            e.drawing_layer = index;
            e.clear_secondary_in_step()
        })
    }

    /// The row menu's Rasterize on row `index` (with the rows selected beside it when it is the
    /// selected one; a group with what is in it): a new row "Layer N" right above the topmost of
    /// them, beside it, with a one-frame drawing on every frame from their first to their last, each
    /// one pixel layer of what they show there; then they are hidden and the new row is selected.
    /// Nothing is done when they show no drawing.
    #[cfg(test)]
    pub(crate) fn rasterize_rows(&mut self, index: usize) -> bool {
        let Some(work) = self.rows_to_rasterize(index) else { return false };
        let Some(drawn) = work.draw(|_| true) else { return false };
        self.land_rasterized(&work, drawn)
    }

    /// What Rasterize on row `index` draws, taken from the project as it is, to be drawn away from
    /// the editor ([`RowsWork::draw`]) and brought back ([`Editor::land_rasterized`]). None when
    /// the rows show no drawing.
    pub(crate) fn rows_to_rasterize(&mut self, index: usize) -> Option<RowsWork> {
        self.clip().and_then(|c| c.layers.get(index))?;
        // lifted pixels land first, in a step of their own
        self.finish_in_hand();
        self.end_text_edit();
        let tops = self.acting_tops(LayerList::Rows, index);
        let clip = self.clip()?;
        let spans: Vec<(u32, u32)> =
            tops.iter().filter_map(|&k| span_of(clip.layers.get(k..block_end(&clip.layers, k))?)).collect();
        let first = spans.iter().map(|s| s.0).min()?.max(1);
        let last = spans.iter().map(|s| s.1).max()?.max(first).min(first.saturating_add(MOST_FRAMES - 1));
        let ids = clip.layers.iter().map(|r| r.id).collect();
        Some(RowsWork {
            project: self.project.clone(),
            scene: self.scene,
            open: self.open_symbol(),
            tops,
            ids,
            frames: (first, last),
            fps: self.fps(),
            size: self.canvas_size(),
            cap: self.shown_cap(),
        })
    }

    /// Whether the clip open is the one of scene `scene` (or symbol `open`), its rows `ids`.
    pub(super) fn still_on(&self, scene: usize, open: Option<Id>, ids: &[Id]) -> bool {
        self.scene == scene
            && self.open_symbol() == open
            && self.clip().is_some_and(|c| c.layers.iter().map(|r| r.id).eq(ids.iter().copied()))
    }

    /// Rows are being rasterized or merged away from the editor (or that is over): meanwhile nothing else
    /// changes the project, undo and redo included.
    pub(crate) fn set_rasterizing(&mut self, on: bool) {
        self.rasterizing = on;
        self.changed();
    }

    pub(crate) fn rasterizing(&self) -> bool {
        self.rasterizing
    }

    /// What was `drawn` of `work` put in as the new row; one undo step. False (and nothing done)
    /// when the clip open now isn't the one it was drawn from, its rows as they were.
    pub(crate) fn land_rasterized(&mut self, work: &RowsWork, drawn: Vec<DrawnFrame>) -> bool {
        if !self.still_on(work.scene, work.open, &work.ids) {
            return false;
        }
        let tops = &work.tops;
        self.step(Step::Rasterized, |e| {
            let Some(clip) = e.clip() else { return false };
            let Some(&top) = tops.iter().min() else { return false };
            let Some(depth) = clip.layers.get(top).map(|r| r.depth) else { return false };
            // named by the rows at the scene's top level, the paper's among them
            let n = clip.layers.iter().filter(|r| r.depth == 0).count() + 1;
            let mut row = e.project.new_animation_layer(&format!("Layer {n}"));
            row.drawings = drawn
                .into_iter()
                .map(|made| {
                    let mut d = e.project.new_drawing(made.frame, 1);
                    if let Some(l) = d.layers.first_mut() {
                        l.pixels = made.pixels;
                        l.transform = made.transform;
                    }
                    d
                })
                .collect();
            row.depth = depth;
            let Some(clip) = e.clip_mut() else { return false };
            for &k in tops {
                if let Some(r) = clip.layers.get_mut(k) {
                    r.visible = false;
                }
            }
            clip.layers.insert(top.min(clip.layers.len()), row);
            e.layer = top;
            e.drawing_layer = 0;
            e.clear_secondary_in_step()
        })
    }
}

#[cfg(test)]
mod tests {
    use tooncraft_engine::blending::Blend;
    use tooncraft_engine::brush::{BlendMode, LineCap, LineJoin};
    use tooncraft_engine::colour::Rgba;
    use tooncraft_engine::effects::{DROP_SHADOW, Effect};
    use tooncraft_engine::geom::Vec2;
    use tooncraft_engine::groups::Group;
    use tooncraft_engine::project::{DrawingLayer, Project};
    use tooncraft_engine::transform::Transform;
    use tooncraft_engine::vector::path_layer::PathArt;
    use tooncraft_engine::vector::{VectorArt, VectorShape};

    use crate::editor::{Editor, Refused};

    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    /// An editor on a 200 × 100 canvas, its one row's drawing's layers as given (top first).
    fn editor(layers: impl FnOnce(&mut Project) -> Vec<DrawingLayer>) -> Editor {
        let mut p = Project::new("t", 200, 100, 24);
        let layers = layers(&mut p);
        if let Some(d) = p.scenes[0].layers[0].drawings.first_mut() {
            d.layers = layers;
            d.settle_groups();
        }
        Editor::new(p)
    }

    /// A pixel layer named `name` with a square of `colour` at (x0..x0 + 20, 40..60).
    fn square(p: &mut Project, name: &str, x0: i32, colour: [u8; 4]) -> DrawingLayer {
        let mut l = p.new_drawing_layer(name);
        l.pixels.paste(x0, 40, 20, 20, &colour.repeat(400));
        l
    }

    /// A vector layer named `name` with a black line 4 thick along row 50 from x0 to x0 + 20.
    fn line(p: &mut Project, name: &str, x0: f32) -> DrawingLayer {
        let mut l = p.new_vector_layer(name);
        let points = [Vec2::new(x0, 50.0), Vec2::new(x0 + 20.0, 50.0)];
        let shape = VectorShape::stroked(&points, Rgba::BLACK, 4.0, LineCap::Butt, LineJoin::Miter);
        l.vector = Some(VectorArt { shapes: vec![shape].into() });
        l.redraw();
        l
    }

    fn layers(e: &Editor) -> &[DrawingLayer] {
        e.current_drawing().map_or(&[], |d| d.layers.as_slice())
    }

    fn names(e: &Editor) -> Vec<&str> {
        layers(e).iter().map(|l| l.name.as_str()).collect()
    }

    #[test]
    fn rasterize_makes_a_vector_layer_one_pixel_layer_in_its_place() {
        let mut e = editor(|p| {
            let mut l = line(p, "Ink", 20.0);
            l.opacity = 0.5;
            l.blend = Blend::Mode(BlendMode::Multiply);
            l.fill_reference = true;
            l.masking.clipped = true;
            l.transform =
                Transform { position: Vec2::new(100.0, 0.0), pivot: Some(Vec2::ZERO), ..Transform::default() };
            l.effects = vec![Effect::new(p.new_id(), DROP_SHADOW)];
            vec![l, square(p, "Under", 0, GREEN)]
        });
        e.select_drawing_layer(1);
        assert!(!e.can_rasterize_layer(1), "a pixel layer isn't offered it");
        assert!(!e.rasterize_layer(1));
        assert!(e.can_rasterize_layer(0));
        let (id, effect) = (layers(&e)[0].id, layers(&e)[0].effects[0].id);
        let steps = e.history.len();
        assert!(e.rasterize_layer(0));
        assert_eq!(e.history.len(), steps + 1);
        let l = &layers(&e)[0];
        assert!(l.vector.is_none() && l.id != id && l.name == "Ink");
        // drawn where it showed, at the strength it showed with; its own settings back to plain
        let px = l.pixels.pixel(130, 50);
        assert!((126..=129).contains(&px[3]), "{px:?}");
        assert_eq!(l.pixels.pixel(30, 50), [0; 4]);
        assert_eq!((l.opacity, l.blend, l.fill_reference), (1.0, tooncraft_engine::blending::NORMAL, false));
        assert!(l.transform.is_identity() && l.keyframes.channels.is_empty());
        assert!(l.masking.clipped, "the mask switches are kept");
        // its effects work on the new layer
        assert_eq!(l.effects.len(), 1);
        assert_ne!(l.effects[0].id, effect);
        assert_eq!(e.selected_drawing_layer(), 0);
        assert!(e.undo());
        assert!(layers(&e)[0].is_vector());
    }

    #[test]
    fn rasterize_makes_a_group_one_layer_and_drops_what_was_in_it() {
        let mut e = editor(|p| {
            let mut g = p.new_layer_group("Head");
            g.transform = Transform { position: Vec2::new(0.0, 20.0), pivot: Some(Vec2::ZERO), ..Transform::default() };
            let mut a = square(p, "A", 0, RED);
            a.depth = 1;
            let mut b = square(p, "B", 40, BLUE);
            b.depth = 1;
            vec![g, a, b, square(p, "Under", 100, GREEN)]
        });
        assert!(e.can_rasterize_layer(0));
        assert!(e.rasterize_layer(0));
        assert_eq!(names(&e), ["Head", "Under"]);
        let l = &layers(&e)[0];
        assert!(!l.is_group() && l.depth == 0);
        // the group's move drawn in
        assert_eq!(l.pixels.pixel(10, 65), RED);
        assert_eq!(l.pixels.pixel(50, 65), BLUE);
        assert_eq!(l.pixels.pixel(10, 45), [0; 4]);
    }

    #[test]
    fn a_locked_or_hidden_layer_or_row_asks_first_and_nothing_changes() {
        let mut e = editor(|p| vec![line(p, "Ink", 20.0), square(p, "Under", 0, GREEN)]);
        assert!(e.set_drawing_layer_locked(0, true));
        let steps = e.history.len();
        assert!(!e.rasterize_layer(0));
        assert_eq!(e.history.len(), steps);
        assert_eq!(e.locked_prompt(), Some(("Ink".to_owned(), "Vector Layer", Refused::Locked)));
        assert!(e.answer_locked_prompt(true));
        assert!(!layers(&e)[0].locked);
        assert!(e.set_drawing_layer_visible(0, false));
        assert!(!e.rasterize_layer(0));
        assert_eq!(e.locked_prompt().map(|(_, _, why)| why), Some(Refused::Hidden));
        assert!(e.answer_locked_prompt(true));
        assert!(layers(&e)[0].visible);
        // a hidden row takes no new layer
        assert!(e.set_layer_visible(0, false));
        assert!(!e.merge_all_visible(0) && !e.merge_down(0) && !e.rasterize_layer(0));
        assert_eq!(e.locked_prompt(), Some(("Layer 1".to_owned(), "Animation Layer", Refused::Hidden)));
        assert!(e.answer_locked_prompt(true));
        assert!(e.merge_down(0));
    }

    #[test]
    fn merge_all_visible_makes_one_layer_of_what_shows_under_the_tapped_one_and_keeps_them() {
        let mut e = editor(|p| {
            let mut top = square(p, "Top", 10, RED);
            top.opacity = 0.5;
            let mut hidden = square(p, "Hidden", 0, BLUE);
            hidden.visible = false;
            vec![top, hidden, square(p, "Under", 0, GREEN)]
        });
        assert!(e.can_merge_all_visible());
        let steps = e.history.len();
        assert!(e.merge_all_visible(1));
        assert_eq!(e.history.len(), steps + 1);
        // right under the tapped layer, standing for it; what was merged left as it was
        assert_eq!(names(&e), ["Top", "Hidden", "Hidden", "Under"]);
        let l = &layers(&e)[2];
        assert!(!l.visible && !l.is_vector() && l.opacity == 1.0);
        // the hidden layer left out, the half-strong red over the green
        assert_eq!(l.pixels.pixel(5, 50), GREEN);
        let px = l.pixels.pixel(15, 50);
        assert!(px[0] > 120 && px[1] > 120 && px[2] == 0 && px[3] == 255, "{px:?}");
        assert!((126..=129).contains(&l.pixels.pixel(25, 50)[3]));
        assert_eq!(e.selected_drawing_layer(), 2);
    }

    #[test]
    fn merge_all_visible_is_offered_for_two_rows_listed_and_keeps_plain_vectors_as_shapes() {
        let e = editor(|p| vec![line(p, "A", 0.0)]);
        assert!(!e.can_merge_all_visible(), "one layer");
        let mut e = editor(|p| {
            let g = p.new_layer_group("G");
            let mut b = line(p, "B", 40.0);
            b.depth = 1;
            vec![g, b]
        });
        assert!(e.can_merge_all_visible(), "one open group with a layer in it");
        if let Some(d) = e.current_drawing_mut() {
            d.layers[0].group = Some(Group { collapsed: true, ..Group::default() });
        }
        assert!(!e.can_merge_all_visible(), "a folded group: one row listed");
        let mut e = editor(|p| vec![line(p, "A", 0.0), line(p, "B", 40.0)]);
        assert!(e.merge_all_visible(0));
        assert_eq!(names(&e), ["A", "A", "B"]);
        assert_eq!(layers(&e)[1].vector.as_ref().map(|a| a.shapes.len()), Some(2));
        // one at half opacity: pixels
        let mut e = editor(|p| {
            let mut b = line(p, "B", 40.0);
            b.opacity = 0.5;
            vec![line(p, "A", 0.0), b]
        });
        assert!(e.merge_all_visible(0));
        assert!(!layers(&e)[1].is_vector());
    }

    #[test]
    fn merge_down_lays_both_into_a_new_plain_layer_standing_for_the_lower() {
        let mut e = editor(|p| {
            let mut lower = square(p, "Lower", 0, GREEN);
            lower.opacity = 0.5;
            lower.blend = Blend::Mode(BlendMode::Screen);
            vec![square(p, "Upper", 30, RED), lower, square(p, "Bottom", 100, BLUE)]
        });
        let ids: Vec<_> = layers(&e).iter().map(|l| l.id).collect();
        assert!(e.merge_down(0));
        assert_eq!(names(&e), ["Lower", "Bottom"]);
        let l = &layers(&e)[0];
        assert!(!ids.contains(&l.id));
        assert_eq!((l.opacity, l.blend), (1.0, tooncraft_engine::blending::NORMAL));
        // the upper at full strength, the lower's half drawn in
        assert_eq!(l.pixels.pixel(40, 50), RED);
        assert!((126..=129).contains(&l.pixels.pixel(10, 50)[3]));
        assert_eq!(e.selected_drawing_layer(), 0);
        // two plain vector layers stay shapes
        let mut e = editor(|p| vec![line(p, "A", 0.0), line(p, "B", 40.0)]);
        assert!(e.merge_down(0));
        assert_eq!(names(&e), ["B"]);
        assert_eq!(layers(&e)[0].vector.as_ref().map(|a| a.shapes.len()), Some(2));
    }

    #[test]
    fn rasterizing_rows_draws_every_frame_onto_a_new_row_above_and_hides_them() {
        let mut e = editor(|p| vec![square(p, "A", 0, RED)]);
        if let Some(row) = e.clip_mut().and_then(|c| c.layers.first_mut()) {
            row.drawings[0].length = 3;
            let mut later = row.drawings[0].clone();
            later.id = 999;
            later.start = 4;
            later.length = 2;
            later.layers[0].id = 998;
            later.layers[0].pixels.paste(100, 40, 20, 20, &BLUE.repeat(400));
            row.drawings.push(later);
        }
        let steps = e.history.len();
        assert!(e.rasterize_rows(0));
        assert_eq!(e.history.len(), steps + 1);
        let clip = e.clip().unwrap();
        let rows: Vec<(&str, bool)> = clip.layers.iter().map(|r| (r.name.as_str(), r.visible)).collect();
        assert_eq!(rows, [("Layer 2", true), ("Layer 1", false)]);
        let row = &clip.layers[0];
        let spans: Vec<(u32, u32)> = row.drawings.iter().map(|d| (d.start, d.length)).collect();
        assert_eq!(spans, [(1, 1), (2, 1), (3, 1), (4, 1), (5, 1)]);
        assert!(row.drawings.iter().all(|d| d.layers.len() == 1 && d.layers[0].name == "Layer 1"));
        assert_eq!(row.drawings[2].layers[0].pixels.pixel(10, 50), RED);
        assert_eq!(row.drawings[3].layers[0].pixels.pixel(110, 50), BLUE);
        assert_eq!(row.drawings[3].layers[0].pixels.pixel(10, 50), RED);
        assert_eq!(e.selected_layer(), 0);
        assert!(e.undo());
        assert_eq!(e.clip().unwrap().layers.len(), 1);
    }

    #[test]
    fn a_rasterized_layer_and_row_are_saved_and_read_back_as_pixels() {
        use tooncraft_engine::projfile;
        let e = editor(|p| vec![line(p, "Ink", 20.0), square(p, "Under", 0, GREEN)]);
        // a file read back, so what is saved patches what it had
        let bytes = projfile::write(&e.project, &e.edit_state(), 0).unwrap();
        let mut e = Editor::new(projfile::read(&bytes).unwrap().project);
        assert!(layers(&e)[0].is_vector());
        assert!(e.rasterize_layer(0));
        assert!(e.rasterize_rows(0));
        let bytes = projfile::write(&e.project, &e.edit_state(), 0).unwrap();
        let back = projfile::read(&bytes).unwrap().project;
        let rows = &back.scenes[0].layers;
        assert_eq!(
            rows.iter().map(|r| (r.name.as_str(), r.visible)).collect::<Vec<_>>(),
            [("Layer 2", true), ("Layer 1", false)]
        );
        let old = &rows[1].drawings[0].layers;
        assert_eq!(
            old.iter().map(|l| (l.name.as_str(), l.is_vector())).collect::<Vec<_>>(),
            [("Ink", false), ("Under", false)]
        );
        assert_eq!(old[0].pixels.pixel(30, 50)[3], 255);
        let made = &rows[0].drawings[0].layers[0];
        assert_eq!(made.pixels.pixel(30, 50)[3], 255);
        assert_eq!(made.pixels.pixel(10, 45), GREEN);
    }

    #[test]
    fn the_menus_offer_rasterize_and_merge_all_visible_where_they_work() {
        use crate::{LayerAction as L, RowAction as R, Session};
        let s = Session::with_canvas(200, 100, 12);
        let last = |s: &Session, i: u32| s.layer_menu(i).last().cloned().unwrap_or_default();
        // one pixel layer: no Rasterize, nothing to merge
        assert!(!s.layer_menu(0).iter().flatten().any(|a| matches!(a, L::Rasterize | L::MergeAllVisible)));
        s.add_drawing_layer();
        // the new layer, of no kind yet, can be made a pixel layer
        assert_eq!(last(&s, 0), [L::Rasterize, L::MergeDown, L::MergeAllVisible]);
        assert!(s.layer_action(0, L::MergeAllVisible));
        assert_eq!(s.drawing_layers().len(), 3);
        let rows = s.row_menu(0);
        let at = rows.iter().position(|g| g == &[R::CreateSymbol]);
        assert!(at.is_some_and(|k| rows.get(k + 1) == Some(&vec![R::Rasterize])));
        assert!(s.row_action(0, R::Rasterize));
        // (its frames may be drawn after a moment, on a busy machine)
        while s.importing() {
            s.import_done();
        }
        assert_eq!(s.timeline().rows.len(), 2);
    }

    /// A path layer named `name`: a line along row 50 from x0 to x0 + 20, stroked `colour` 4 thick,
    /// placed where it is.
    fn path(p: &mut Project, name: &str, x0: f32, colour: Rgba) -> DrawingLayer {
        let points = [Vec2::new(x0, 50.0), Vec2::new(x0 + 20.0, 50.0)];
        let shape = VectorShape::stroked(&points, colour, 4.0, LineCap::Butt, LineJoin::Miter);
        let mut l = p.new_path_layer(name, PathArt { shape, ..PathArt::default() });
        if let Some(c) = l.content_centre() {
            l.transform = Transform::still_at(c);
        }
        l
    }

    /// A folded group named `name` holding `children` (top first).
    fn group(
        p: &mut Project,
        name: &str,
        children: impl FnOnce(&mut Project) -> Vec<DrawingLayer>,
    ) -> Vec<DrawingLayer> {
        let children = children(p);
        let mut g = p.new_layer_group(name);
        g.group = Some(Group { collapsed: true, ..Group::default() });
        std::iter::once(g)
            .chain(children.into_iter().map(|mut c| {
                c.depth = 1;
                c
            }))
            .collect()
    }

    fn kinds(e: &Editor) -> Vec<(&str, &str, usize)> {
        layers(e)
            .iter()
            .map(|l| {
                let kind = if l.is_group() {
                    "group"
                } else if l.is_path() {
                    "path"
                } else if l.is_vector() {
                    "vector"
                } else {
                    "pixels"
                };
                (l.name.as_str(), kind, l.depth)
            })
            .collect()
    }

    #[test]
    fn merge_down_keeps_paths_as_shapes_or_one_path() {
        // two path layers of one style: one path layer of both paths, standing for the lower
        let mut e = editor(|p| vec![path(p, "A", 0.0, Rgba::BLACK), path(p, "B", 60.0, Rgba::BLACK)]);
        assert!(e.merge_down(0));
        assert_eq!(kinds(&e), [("B", "path", 0)]);
        let l = &layers(&e)[0];
        assert_eq!(l.path.as_ref().map(|a| a.shape.subpaths.len()), Some(2));
        // drawn where both were
        assert!(l.pixels.pixel(10, 50)[3] > 0 && l.pixels.pixel(70, 50)[3] > 0);
        // of two styles: a vector layer of both
        let mut e = editor(|p| vec![path(p, "A", 0.0, Rgba::BLACK), path(p, "B", 60.0, Rgba::WHITE)]);
        assert!(e.merge_down(0));
        assert_eq!(kinds(&e), [("B", "vector", 0)]);
        assert_eq!(layers(&e)[0].vector.as_ref().map(|a| a.shapes.len()), Some(2));
        // a path onto a vector layer: a vector layer
        let mut e = editor(|p| vec![path(p, "A", 0.0, Rgba::BLACK), line(p, "Ink", 60.0)]);
        assert!(e.merge_down(0));
        assert_eq!(kinds(&e), [("Ink", "vector", 0)]);
        // a path with a rounded corner isn't plain: pixels
        let mut e = editor(|p| {
            let mut a = path(p, "A", 0.0, Rgba::BLACK);
            if let Some(art) = a.path.as_mut() {
                art.corners.insert((0, 0), 3.0);
            }
            vec![a, path(p, "B", 60.0, Rgba::BLACK)]
        });
        assert!(e.merge_down(0));
        assert_eq!(kinds(&e), [("B", "pixels", 0)]);
    }

    #[test]
    fn merge_down_makes_two_vector_groups_one_group_of_what_both_held() {
        let mut e = editor(|p| {
            let upper = group(p, "Upper", |p| vec![path(p, "Shape 1", 0.0, Rgba::BLACK)]);
            let lower = group(p, "Lower", |p| vec![path(p, "Shape 2", 60.0, Rgba::BLACK), line(p, "Ink", 120.0)]);
            upper.into_iter().chain(lower).collect()
        });
        assert!(e.can_merge_down(0));
        assert!(e.merge_down(0));
        assert_eq!(
            kinds(&e),
            [("Lower", "group", 0), ("Shape 1", "path", 1), ("Shape 2", "path", 1), ("Ink", "vector", 1)]
        );
        assert_eq!(e.selected_drawing_layer(), 0);
        // a group moved: what it held is placed where it showed
        let mut e = editor(|p| {
            let mut upper = group(p, "Upper", |p| vec![path(p, "Shape 1", 0.0, Rgba::BLACK)]);
            upper[0].transform =
                Transform { position: Vec2::new(50.0, 0.0), pivot: Some(Vec2::ZERO), ..Transform::default() };
            let lower = group(p, "Lower", |p| vec![path(p, "Shape 2", 120.0, Rgba::BLACK)]);
            upper.into_iter().chain(lower).collect()
        });
        assert!(e.merge_down(0));
        let moved = &layers(&e)[1];
        assert_eq!(moved.name, "Shape 1");
        assert!(moved.pixels.pixel(60, 50)[3] > 0 && moved.pixels.pixel(10, 50)[3] == 0);
        // a group holding pixels merges down whole, as it shows, into a pixel layer
        let mut e = editor(|p| {
            let upper = group(p, "Upper", |p| vec![square(p, "Px", 0, RED)]);
            let lower = group(p, "Lower", |p| vec![path(p, "Shape 2", 60.0, Rgba::BLACK)]);
            upper.into_iter().chain(lower).collect()
        });
        assert!(e.can_merge_down(0) && e.merge_down(0));
        let made = &layers(&e)[0];
        assert!(made.name == "Lower" && !made.is_group() && made.vector.is_none() && made.path.is_none());
    }

    #[test]
    fn merge_all_visible_keeps_paths_as_shapes_or_a_group_of_paths() {
        // a plain path and a vector group that can become a vector layer: one vector layer
        let mut e = editor(|p| {
            let mut all = vec![path(p, "Top", 0.0, Rgba::BLACK)];
            all.extend(group(p, "G", |p| vec![path(p, "Shape 1", 60.0, Rgba::BLACK)]));
            all
        });
        assert!(e.merge_all_visible(0));
        assert_eq!(kinds(&e)[1], ("Top", "vector", 0));
        assert_eq!(layers(&e)[1].vector.as_ref().map(|a| a.shapes.len()), Some(2));
        // a group that can't (a rounded corner) and no vector layer: a folded group of the paths
        let mut e = editor(|p| {
            let mut all = vec![path(p, "Top", 0.0, Rgba::BLACK)];
            let mut round = path(p, "Round", 60.0, Rgba::BLACK);
            if let Some(art) = round.path.as_mut() {
                art.corners.insert((0, 1), 2.0);
            }
            all.extend(group(p, "G", |_| vec![round]));
            all
        });
        assert!(e.merge_all_visible(0));
        assert_eq!(&kinds(&e)[1..4], [("Top", "group", 0), ("Top", "path", 1), ("Round", "path", 1)]);
        assert!(layers(&e)[1].group.is_some_and(|g| g.collapsed));
        assert_eq!(layers(&e)[3].path.as_ref().map(|a| a.corners.get(&(0, 1)).copied()), Some(Some(2.0)));
        // the originals stay
        assert_eq!(kinds(&e)[0], ("Top", "path", 0));
        // with a vector layer among them: pixels
        let mut e = editor(|p| {
            let mut all = vec![line(p, "Ink", 0.0)];
            let mut round = path(p, "Round", 60.0, Rgba::BLACK);
            if let Some(art) = round.path.as_mut() {
                art.corners.insert((0, 1), 2.0);
            }
            all.extend(group(p, "G", |_| vec![round]));
            all
        });
        assert!(e.merge_all_visible(0));
        assert_eq!(kinds(&e)[1], ("Ink", "pixels", 0));
    }

    /// Rasterize makes the symbols' and videos' pictures of the rows it draws, not those of the rows
    /// beside them, and draws the same.
    #[test]
    fn rasterizing_a_row_makes_no_picture_for_the_rows_beside_it() {
        let mut p = Project::new("t", 200, 100, 24);
        let mut inner = p.new_animation_layer("Inner");
        inner.drawings = (0..4u32)
            .map(|k| {
                let mut d = p.new_drawing(k + 1, 1);
                d.layers[0].pixels.paste(k.cast_signed(), 0, 1, 1, &RED);
                d
            })
            .collect();
        let clip = p.new_symbol("S", (200, 100), 24, vec![inner]);
        let rows: Vec<_> = (0..3)
            .map(|k| {
                let mut row = p.new_animation_layer(&format!("Row {k}"));
                let mut d = p.new_drawing(1, 4);
                d.layers = vec![p.new_symbol_layer("Layer 1", clip, Vec2::ZERO)];
                row.drawings = vec![d];
                row
            })
            .collect();
        p.scenes[0].layers = rows;
        p.scenes[0].layers[2].video = Some(9);
        let mut e = Editor::new(p);
        let work = e.rows_to_rasterize(0).unwrap();
        let (clip, told) = work.drawn_clip().unwrap();
        let symbols = clip.layers.iter().flat_map(|r| &r.drawings).flat_map(|d| &d.layers).filter(|l| l.is_symbol());
        assert_eq!((symbols.count(), clip.layers.iter().filter(|r| r.is_video()).count(), told), (1, 0, true));
        let drawn = work.draw(|_| true).unwrap();
        let places: Vec<_> = drawn.iter().map(|d| (0..8).find(|&x| d.pixels.pixel(x, 0) == RED)).collect();
        assert_eq!(places, [Some(0), Some(1), Some(2), Some(3)]);
    }
}
