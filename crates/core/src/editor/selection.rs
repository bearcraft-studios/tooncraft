//! The selection and the pixels it lifts. A selection is a list of areas over the canvas (see the
//! engine's `selection`), one per open project, kept through layer, frame and tool changes but not
//! in the project file; the selection tool draws its areas (`select_tool`). While one exists the
//! canvas outside it is hatched, brushes, the eraser, the smudge and the fill stay inside it, and
//! the transform tool works on the selected pixels of a pixel layer instead of the layer: they are
//! lifted out (the layer itself unchanged), the gizmo moves, turns, scales and flips them, and
//! they are dropped back, resampled by the resizing filter, as one undo step that also clears the
//! selection: when the tool, the layer or the frame changes, on a tap outside the box, when the
//! selection is cleared, or before any other change. Perspective and Warp bend them too.

use crate::editor::Step;
use tooncraft_engine::geom::{Affine, IRect, Vec2};
use tooncraft_engine::lift::{Lift, ResizingFilter};
use tooncraft_engine::raster::Raster;
use tooncraft_engine::selection::{MAX_SOFT_EDGE, Selection, Shape};

use super::Editor;
use super::select_tool::{OpenArea, SelectionMode};

/// How far the transform tool's second tap grows the box round the layer's content, canvas
/// pixels.
pub const QUICK_MARGIN: f32 = 10.0;

/// The selection's state in the editor.
#[derive(Clone, Debug)]
pub(super) struct SelectionState {
    /// What is selected (none: no selection).
    pub area: Option<Selection>,
    /// Its mask over the canvas (kept with `area`), for the hatching.
    pub mask: Option<Raster>,
    /// The area being drawn with the selection tool.
    pub open: Option<OpenArea>,
    /// The selection tool's options: new areas take away (else add); how areas are drawn;
    /// Settings › Tools › Manually Close Selections.
    pub subtract: bool,
    pub mode: SelectionMode,
    pub manual_close: bool,
    /// The selected pixels lifted out of a layer, and where they go.
    pub lift: Option<Lift>,
    /// Where the lifted pixels' own pivot is (their coordinates) while temporary pivots are on.
    pub pivot: Option<Vec2>,
    pub filter: ResizingFilter,
    /// Settings › Tools › Quick Selection with Second Button Tap and Temporary Pivots Enabled.
    pub quick: bool,
    pub temporary_pivot: bool,
    /// Settings › Appearance › Selection Mask Visibility (0..1).
    pub visibility: f32,
    /// Perspective or Warp picked on a layer without a selection, waiting for the answer to
    /// whether to edit its whole content.
    pub asking: Option<super::ScalingMode>,
    /// The bent lifted pixels as they show, and what they were made from.
    pub preview: Option<(String, Raster)>,
}

impl Default for SelectionState {
    fn default() -> SelectionState {
        SelectionState {
            area: None,
            mask: None,
            open: None,
            subtract: false,
            mode: SelectionMode::Freehand,
            manual_close: true,
            lift: None,
            pivot: None,
            filter: ResizingFilter::Bilinear,
            quick: true,
            temporary_pivot: false,
            visibility: 1.0,
            asking: None,
            preview: None,
        }
    }
}

/// The texture ids the renderer keeps the lifted pixels, what their layer keeps, and the
/// selection's mask under (none of the project's ids reach them).
pub(super) const REST_ID: u64 = u64::MAX - 1;
pub(super) const LIFTED_ID: u64 = u64::MAX - 2;
pub(super) const MASK_ID: u64 = u64::MAX - 3;

impl Editor {
    /// Whether something is selected, or the selection tool is drawing the first area.
    pub fn has_selection(&self) -> bool {
        self.sel.area.is_some() || self.sel.open.is_some()
    }

    /// The selection (none while nothing is selected).
    pub fn selection(&self) -> Option<&Selection> {
        self.sel.area.as_ref()
    }

    /// Sets what is selected, its mask over the canvas with it.
    pub(super) fn set_selection(&mut self, area: Option<Selection>) {
        let (w, h) = self.canvas_size();
        self.sel.mask = area.as_ref().map(|a| a.mask(Affine::IDENTITY, w, h));
        self.sel.area = area;
        self.selection_changes += 1;
        self.changed();
    }

    pub fn resizing_filter(&self) -> ResizingFilter {
        self.sel.filter
    }

    /// The transform tool's Resizing Filter.
    pub fn set_resizing_filter(&mut self, filter: ResizingFilter) {
        if self.sel.filter != filter {
            self.sel.filter = filter;
            self.changed();
        }
    }

    pub fn set_quick_selection(&mut self, on: bool) {
        self.sel.quick = on;
    }

    /// Settings › Tools › Temporary Pivots Enabled (the menu's Enable Pivot with a selection).
    pub fn set_temporary_pivot(&mut self, on: bool) {
        if self.sel.temporary_pivot != on {
            self.sel.temporary_pivot = on;
            self.settings_changed = true;
            self.changed();
        }
    }

    pub fn temporary_pivot(&self) -> bool {
        self.sel.temporary_pivot
    }

    pub fn set_selection_visibility(&mut self, v: f32) {
        let v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 1.0 };
        if self.sel.visibility != v {
            self.sel.visibility = v;
            self.changed();
        }
    }

    /// Whether the selection's hatching shows over the canvas (and drifts): a selection made, its
    /// hatching not hidden.
    pub(crate) fn hatching_shows(&self) -> bool {
        self.sel.mask.is_some() && self.sel.visibility > 0.0
    }

    /// The selection's mask and how strongly its hatching shows, for drawing.
    pub(super) fn selection_shown(&self) -> Option<(&Raster, f32)> {
        self.sel.mask.as_ref().map(|m| (m, self.sel.visibility))
    }

    /// The selection's mask in the own pixels of layer `index` of the current drawing (none
    /// without a selection).
    pub(super) fn layer_mask(&self, index: usize) -> Option<Raster> {
        let area = self.sel.area.as_ref()?;
        let l = self.current_drawing()?.layers.get(index)?;
        let back = self.drawing_layer_world(index)?.inverse()?;
        let mut mask = area.mask(back, l.pixels.width(), l.pixels.height());
        if l.is_pixel() && area.soft_edge == 0.0 {
            let (cols, rows) = mask.grid();
            for ty in 0..rows {
                for tx in 0..cols {
                    if let Some(t) = mask.tile_mut(tx, ty) {
                        for p in t.px.as_chunks_mut::<4>().0.iter_mut() {
                            p[3] = if p[3] >= 128 { 255 } else { 0 };
                        }
                    }
                }
            }
            mask.drop_clear_tiles();
        }
        Some(mask)
    }

    /// The transform tool's second tap: with nothing selected, selects a rectangle round the
    /// selected layer's content on this frame, grown by [`QUICK_MARGIN`] each side (round the
    /// canvas when it has none); with a selection, lets it go. One undo step.
    pub fn quick_select(&mut self) -> bool {
        if self.has_selection() {
            return self.clear_selection();
        }
        self.select_layer_contents()
    }

    /// Selects a rectangle round the selected layer's content on this frame (where it shows on
    /// the canvas, past its edge too), grown by [`QUICK_MARGIN`] each side; round the canvas when
    /// it has none. One undo step.
    pub fn select_layer_contents(&mut self) -> bool {
        let i = self.selected_drawing_layer();
        let (w, h) = self.canvas_size();
        let content = self.current_drawing().and_then(|d| d.layers.get(i)).map(|l| l.pixels.content_bounds());
        let world = self.drawing_layer_world(i).unwrap_or(Affine::IDENTITY);
        let [x0, y0, x1, y1] = match content.filter(|r| !r.is_empty()) {
            Some(r) => mapped_box(r, world),
            None => [0.0, 0.0, w as f32, h as f32],
        };
        let m = QUICK_MARGIN;
        let area = Selection::of(Shape::Rect([x0 - m, y0 - m, x1 + m, y1 + m]));
        let done = self.step(Step::Selection, |e| {
            e.set_selection(Some(area));
            true
        });
        // a path layer's points inside it are marked
        self.mark_selected_points();
        done
    }

    /// Lets the selection go (the top bar's Deselect, the right bar's button), dropping what it
    /// lifted and any area being drawn. One undo step.
    pub fn clear_selection(&mut self) -> bool {
        let open = self.sel.open.take().is_some();
        if self.sel.area.is_none() {
            if open {
                self.let_points_go();
                self.changed();
            }
            return open;
        }
        // a path layer's points the selection marked go with it
        self.let_points_go();
        if self.drop_lift() {
            return true;
        }
        self.step(Step::Selection, |e| {
            e.set_selection(None);
            // Perspective or Warp mode with nothing left to bend
            e.settle_warp_mode();
            true
        })
    }

    /// Inverts the selection (not an undo step of its own).
    pub fn invert_selection(&mut self) -> bool {
        let Some(mut area) = self.sel.area.clone().filter(|a| !a.areas.is_empty()) else { return false };
        self.end_stroke();
        self.drop_lift();
        area.inverted = !area.inverted;
        self.set_selection(Some(area));
        // a path layer's points are marked again
        self.mark_selected_points();
        true
    }

    /// The selection's soft edge, canvas pixels (none without a selection).
    pub fn soft_edge(&self) -> Option<f32> {
        self.sel.area.as_ref().map(|a| a.soft_edge)
    }

    /// Sets the soft edge (0..200 canvas pixels): one undo step while it is dragged.
    pub fn set_soft_edge(&mut self, px: f32) -> bool {
        let v = if px.is_finite() { px.clamp(0.0, MAX_SOFT_EDGE) } else { return false };
        let Some(mut area) = self.sel.area.clone() else { return false };
        if area.soft_edge == v {
            return false;
        }
        area.soft_edge = v;
        self.step_merging(Step::SoftEdge, ("soft edge", 0), |e| {
            e.set_selection(Some(area));
            true
        })
    }

    /// Whether the transform tool works on a selection's pixels (its top bar shows the resizing
    /// filter).
    pub fn works_on_selection(&self) -> bool {
        self.tool == super::Tool::Pointer && self.lift_target().is_some()
    }

    /// Clears the selected pixels of the selected pixel layer (the trash, with a selection) and
    /// lets the selection go. One undo step; what was lifted and moved is let go of too.
    pub fn clear_selected_pixels(&mut self) -> bool {
        if self.sel.area.is_none() {
            return false;
        }
        self.sel.lift = None;
        self.sel.pivot = None;
        let i = self.selected_drawing_layer();
        let Some(mask) = self.layer_mask(i) else { return false };
        let Some(l) = self
            .current_drawing()
            .and_then(|d| d.layers.get(i))
            .filter(|l| !l.is_vector() && !l.is_symbol() && !l.is_path() && !l.is_text() && !l.locked)
        else {
            return false;
        };
        let Some(cut) = Lift::take(l.id, &l.pixels, Some(&mask)) else { return false };
        self.step(Step::PixelsCleared, |e| {
            let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(i)) else { return false };
            l.pixels = cut.rest;
            l.settle_pivot();
            let id = l.id;
            e.set_selection(None);
            e.recentre_holders(id);
            true
        })
    }

    /// The selected pixel layer's index when the transform tool works on its pixels: those a
    /// selection holds, or (Automatic Pixel Edit Mode Switching) all of them with no selection.
    pub(super) fn lift_target(&self) -> Option<usize> {
        self.selection_lift_target().or_else(|| self.pixel_edit_target())
    }

    /// The selected pixel layer's index when the transform tool works on a selection's pixels.
    pub(super) fn selection_lift_target(&self) -> Option<usize> {
        self.sel.area.as_ref()?;
        let super::transform::Target::Layer(i) = self.transform_target()? else { return None };
        let l = self.current_drawing()?.layers.get(i)?;
        l.is_pixel().then_some(i)
    }

    /// Settings › Tools › Automatic Pixel Edit Mode Switching: with no selection, the transform
    /// tool edits the selected pixel layer's pixels (all of them, as a selection's) rather than the
    /// layer's own transform, unless the layer's transform is animated or set up to be: keyframe
    /// mode is on, the layer has keys on its transform, a Perspective or Warp effect, or its row
    /// is in the transform hierarchy. One pixel layer selected alone; the setting off, never.
    pub(super) fn pixel_edit_target(&self) -> Option<usize> {
        if !self.pixel_edit_switching
            || self.sel.area.is_some()
            || self.keyframe_mode
            || !self.secondary_layers.is_empty()
            || !self.secondary_rows.is_empty()
        {
            return None;
        }
        let super::transform::Target::Layer(i) = self.transform_target()? else { return None };
        let l = self.current_drawing()?.layers.get(i)?;
        let bent = l.effects.iter().any(|e| {
            matches!(
                e.kind,
                tooncraft_engine::effects::EffectKind::Perspective(_) | tooncraft_engine::effects::EffectKind::Warp(_)
            )
        });
        let row = self.clip()?.layers.get(self.layer)?;
        let in_hierarchy = self.clip()?.hierarchy.contains(row.id);
        (l.is_pixel() && !tooncraft_engine::transform::has_keys(&l.keyframes) && !bent && !in_hierarchy).then_some(i)
    }

    /// The selected pixels of the selected layer (with no selection, all of them: see
    /// [`Editor::pixel_edit_target`]), lifted now if they weren't (none when nothing painted is
    /// there).
    pub(super) fn ensure_lift(&mut self) -> Option<&Lift> {
        let i = self.lift_target()?;
        let l = self.current_drawing()?.layers.get(i)?;
        if self.sel.lift.as_ref().is_some_and(|lift| lift.layer == l.id) {
            return self.sel.lift.as_ref();
        }
        let id = l.id;
        // another layer's pixels moved and not dropped yet land first, never thrown away for these
        // (the selection goes with them: nothing is lifted by this press)
        if self.lift_pending() {
            self.drop_lift();
            return None;
        }
        // the selection in the layer's own coordinates (and past the canvas, where its shapes
        // take in what lies there: a picture moved partly past the page comes back whole); none:
        // the whole layer, past the canvas too (dropped as far past it as it goes, as a
        // selection's pixels are)
        let lift = match self.sel.area.clone() {
            Some(area) => {
                let local = self.layer_mask(i)?;
                let world = self.drawing_layer_world(i)?;
                let holds = |x: f32, y: f32| area.contains(world.apply(Vec2::new(x, y)));
                let l = self.current_drawing()?.layers.get(i)?;
                Lift::take_past(id, &l.pixels, &local, &holds)?
            }
            None => {
                let l = self.current_drawing()?.layers.get(i)?;
                Lift::take_whole(id, &l.pixels)?
            }
        };
        self.sel.pivot = Some(lift.middle());
        self.sel.lift = Some(lift);
        self.sel.lift.as_ref()
    }

    /// Whether lifted pixels wait to be dropped (moved, turned, scaled or flipped).
    pub fn lift_pending(&self) -> bool {
        self.sel.lift.as_ref().is_some_and(Lift::moved)
    }

    /// Drops the lifted pixels where they show and clears the selection: one undo step. False
    /// when nothing waited to be dropped (what was lifted is let go).
    pub(crate) fn drop_lift(&mut self) -> bool {
        self.sel.preview = None;
        // (Perspective and Warp mode stay while there is still something to bend: an effect
        // selected, or the selection's pixels)
        let Some(lift) = self.sel.lift.take() else {
            self.settle_warp_mode();
            return false;
        };
        self.sel.pivot = None;
        if !lift.moved() {
            self.settle_warp_mode();
            self.changed();
            return false;
        }
        let before = self.snapshot();
        let found = self.land_lift(&lift);
        if found {
            self.set_selection(None);
            self.record_step(Step::Transform, before);
            self.merging = None;
        }
        self.settle_warp_mode();
        self.changed();
        found
    }

    /// Writes the lifted pixels into their layer where they show. False when the open clip
    /// doesn't hold it.
    pub(super) fn land_lift(&mut self, lift: &Lift) -> bool {
        let pixels = lift.dropped(self.sel.filter);
        let mut found = false;
        if let Some(scene) = super::open_clip(&mut self.project, self.scene, self.entered.last().map(|x| x.clip)) {
            for row in &mut scene.layers {
                for d in &mut row.drawings {
                    for l in d.layers.iter_mut().filter(|l| l.id == lift.layer) {
                        l.pixels = pixels.clone();
                        l.settle_pivot();
                        found = true;
                    }
                }
            }
        }
        if found {
            self.recentre_holders(lift.layer);
        }
        found
    }

    /// Puts the lifted pixels back where they were (undo while they wait to be dropped).
    pub(super) fn reset_lift(&mut self) -> bool {
        let Some(lift) = self.sel.lift.as_mut() else { return false };
        if !lift.moved() {
            return false;
        }
        lift.transform = tooncraft_engine::transform::Transform::still_at(lift.middle());
        lift.distortion = tooncraft_engine::distort::Distortion::default();
        self.sel.pivot = Some(lift.middle());
        self.changed();
        true
    }

    /// Brings the picture of bent lifted pixels up to date (made on the processor, where they
    /// show on their layer, each time they are bent or moved).
    pub(super) fn update_lift_preview(&mut self) {
        if let Some(mut work) = self.lift_work() {
            work.run();
            self.lift_take(work);
        }
    }

    /// What the picture of bent lifted pixels is made from, when it must be made again (see
    /// [`LiftWork`]); none bent, none shown. Quick, for while the session is held.
    pub(super) fn lift_work(&mut self) -> Option<LiftWork> {
        let Some(lift) = self.sel.lift.as_ref().filter(|l| !l.distortion.is_flat()) else {
            self.sel.preview = None;
            return None;
        };
        let key = lift_key(lift, self.sel.filter);
        if self.sel.preview.as_ref().is_some_and(|(k, _)| *k == key) {
            return None;
        }
        Some(LiftWork { key, lift: lift.clone(), filter: self.sel.filter, picture: None })
    }

    /// Takes the picture `work` made: shown while pixels lifted from the same layer are bent, and
    /// up to date when they are still bent as they were then (else made again next time). Whether
    /// it was.
    pub(super) fn lift_take(&mut self, work: LiftWork) -> bool {
        let Some(picture) = work.picture else { return false };
        let Some(lift) = self.sel.lift.as_ref().filter(|l| !l.distortion.is_flat() && l.layer == work.lift.layer)
        else {
            return true;
        };
        let current = lift_key(lift, self.sel.filter) == work.key;
        self.sel.preview = Some((work.key, picture));
        current
    }

    /// Whether the picture of bent lifted pixels waits to be made again.
    pub(super) fn lift_stale(&self) -> bool {
        self.sel.lift.as_ref().filter(|l| !l.distortion.is_flat()).is_some_and(|lift| {
            let key = lift_key(lift, self.sel.filter);
            self.sel.preview.as_ref().is_none_or(|(k, _)| *k != key)
        })
    }

    /// The map from the lifted pixels' layer to the canvas (none while nothing is lifted from the
    /// current drawing).
    pub(super) fn lift_world(&self) -> Option<Affine> {
        let lift = self.sel.lift.as_ref()?;
        let d = self.current_drawing()?;
        let i = d.layers.iter().position(|l| l.id == lift.layer)?;
        self.drawing_layer_world(i)
    }
}

/// What the picture of bent lifted pixels is made from, as words to compare.
fn lift_key(lift: &Lift, filter: ResizingFilter) -> String {
    format!("{:?}{:?}{:?}{}", lift.transform, lift.distortion, filter, lift.layer)
}

/// The picture of bent lifted pixels made away from the session (each pixel through the bent
/// box): what it is made from, and the picture once made.
#[derive(Debug)]
pub(crate) struct LiftWork {
    key: String,
    lift: Lift,
    filter: ResizingFilter,
    picture: Option<Raster>,
}

impl LiftWork {
    pub(super) fn run(&mut self) {
        self.picture = Some(self.lift.placed(self.filter));
    }
}

/// The box round rectangle `r` (a layer's own pixels) where `m` puts it.
fn mapped_box(r: IRect, m: Affine) -> [f32; 4] {
    let corners =
        [(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1)].map(|(x, y)| m.apply(Vec2::new(x as f32, y as f32)));
    let xs = corners.map(|p| p.x);
    let ys = corners.map(|p| p.y);
    let min = |v: [f32; 4]| v.iter().copied().fold(f32::INFINITY, f32::min);
    let max = |v: [f32; 4]| v.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    [min(xs), min(ys), max(xs), max(ys)]
}

#[cfg(test)]
mod tests {
    use tooncraft_engine::geom::{Affine, IRect, Vec2};
    use tooncraft_engine::lift::ResizingFilter;
    use tooncraft_engine::project::{DrawingLayer, Project};

    use super::{LIFTED_ID, REST_ID};
    use crate::editor::{Editor, ScalingMode, Tool, Viewport};

    const BLACK: [u8; 4] = [0, 0, 0, 255];
    const RED: [u8; 4] = [255, 0, 0, 255];

    /// An editor on a 200 × 100 canvas shown 1:1 at the screen's top left, a black square at
    /// (40..60, 40..60) with a red corner (40..45, 40..45), the transform tool picked.
    fn editor() -> Editor {
        let mut e = Editor::new(Project::new("t", 200, 100, 24));
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        e.view = tooncraft_engine::view::View::from_affine(Affine::IDENTITY);
        if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(0)) {
            l.pixels.paste(40, 40, 20, 20, &BLACK.repeat(20 * 20));
            l.pixels.paste(40, 40, 5, 5, &RED.repeat(5 * 5));
            l.settle_pivot();
        }
        e.tap_tool(Tool::Pointer);
        e
    }

    fn layer(e: &Editor) -> &DrawingLayer {
        &e.current_drawing().unwrap().layers[0]
    }

    fn drag(e: &mut Editor, from: Vec2, to: Vec2) {
        assert!(e.stroke_begin(from, 1.0));
        e.stroke_to(from.lerp(to, 0.5), 1.0);
        e.stroke_to(to, 1.0);
        e.stroke_end();
    }

    fn tap(e: &mut Editor, at: Vec2) {
        e.stroke_begin(at, 1.0);
        e.stroke_end();
    }

    #[test]
    fn a_second_tap_selects_round_the_layer_s_content_and_a_third_lets_it_go() {
        let mut e = editor();
        assert!(!e.has_selection() && !e.works_on_selection());
        assert!(e.tap_tool(Tool::Pointer));
        assert!(e.has_selection() && e.works_on_selection());
        // the rectangle round the content, 10 pixels larger each side
        let mask = e.sel.mask.as_ref().unwrap();
        assert_eq!((mask.pixel(30, 30)[3], mask.pixel(69, 69)[3]), (255, 255));
        assert_eq!((mask.pixel(29, 50)[3], mask.pixel(70, 50)[3]), (0, 0));
        // the box hugs the selected pixels; no pivot of their own
        let g = e.transform_gizmo().unwrap();
        assert_eq!((g.corners[0].x, g.corners[0].y, g.corners[2].x, g.corners[2].y), (40.0, 40.0, 60.0, 60.0));
        assert_eq!(g.pivot, None);
        // the selection is an undo step
        assert!(e.undo());
        assert!(!e.has_selection());
        // a third tap lets it go, as a step of its own
        e.tap_tool(Tool::Pointer);
        assert!(e.has_selection());
        e.tap_tool(Tool::Pointer);
        assert!(!e.has_selection());
        assert!(e.undo());
        assert!(e.has_selection());
        // with the setting off, a second tap selects nothing
        e.clear_selection();
        e.set_quick_selection(false);
        e.tap_tool(Tool::Pointer);
        assert!(!e.has_selection());
    }

    #[test]
    fn a_second_tap_on_an_empty_layer_selects_round_the_canvas() {
        let mut e = editor();
        e.current_drawing_mut().unwrap().layers[0].pixels.clear();
        e.tap_tool(Tool::Pointer);
        let s = e.selection().unwrap();
        assert_eq!(s.areas[0].shape, tooncraft_engine::selection::Shape::Rect([-10.0, -10.0, 210.0, 110.0]));
    }

    #[test]
    fn moving_lifts_the_pixels_and_a_tap_round_the_box_drops_them_in_one_undo_step() {
        let mut e = editor();
        e.set_transform_snapping(false);
        e.tap_tool(Tool::Pointer);
        let before = layer(&e).pixels.clone();
        drag(&mut e, Vec2::new(50.0, 50.0), Vec2::new(80.0, 50.0));
        // nothing written yet: the frame shows the layer's rest and the lifted pixels, moved
        assert_eq!(layer(&e).pixels, before);
        assert!(e.lift_pending() && e.can_undo());
        {
            let f = e.render_frame();
            let ids: Vec<u64> = f.leaves().iter().map(|l| l.id).collect();
            assert_eq!(ids, vec![REST_ID, LIFTED_ID]);
            assert!(f.selection.is_some());
            let moved = f.leaves()[1].transform;
            assert_eq!((moved[4], moved[5]), (30.0, 0.0));
        }
        // a tap round the box drops them and lets the selection go
        tap(&mut e, Vec2::new(150.0, 90.0));
        assert!(!e.has_selection() && !e.lift_pending());
        assert_eq!(layer(&e).pixels.pixel(72, 42), RED);
        assert_eq!(layer(&e).pixels.pixel(85, 55), BLACK);
        assert_eq!(layer(&e).pixels.pixel(45, 50), [0; 4]);
        // the layer's pivot follows its content
        assert_eq!(layer(&e).transform.pivot, Some(Vec2::new(80.0, 50.0)));
        // one undo step back to before the lift, the selection with it
        assert!(e.undo());
        assert_eq!(layer(&e).pixels, before);
        assert!(e.has_selection());
    }

    /// A picture moved half past the page with the transform tool's selection (its second tap)
    /// and dropped, then selected again the same way and moved back, comes back whole; and scaled
    /// up past the page it keeps what lies there (a tester's picture came back cut flat where the
    /// page's edge had been).
    #[test]
    fn a_picture_moved_past_the_page_and_back_with_the_selection_comes_back_whole() {
        let mut e = editor();
        e.set_transform_snapping(false);
        let before = layer(&e).pixels.clone();
        let whole = IRect::new(30, 30, 230, 70);
        // the second tap, then 150 right: the square at 190..210, half past the right edge (200)
        assert!(e.tap_tool(Tool::Pointer));
        drag(&mut e, Vec2::new(50.0, 50.0), Vec2::new(200.0, 50.0));
        e.tap_tool(Tool::Brush);
        assert!(!e.has_selection());
        let moved = layer(&e).pixels.clone();
        assert!(moved.has_beyond());
        assert_eq!(moved.content_bounds(), IRect::new(190, 40, 210, 60));
        assert_eq!((moved.pixel_at(192, 42), moved.pixel_at(205, 50)), (RED, BLACK));
        // selected again (the tool picked, its second tap: round all of it, past the page too)
        // and 150 back
        e.tap_tool(Tool::Pointer);
        assert!(e.tap_tool(Tool::Pointer));
        let g = e.transform_gizmo().unwrap();
        assert_eq!((g.corners[0].x, g.corners[2].x), (190.0, 210.0));
        drag(&mut e, Vec2::new(195.0, 50.0), Vec2::new(45.0, 50.0));
        e.tap_tool(Tool::Brush);
        let back = &layer(&e).pixels;
        assert_eq!(back.content_bounds(), before.content_bounds());
        assert_eq!(back.read_rect_any(whole), before.read_rect_any(whole));
        assert!(!back.has_beyond() || back.read_rect_any(IRect::new(200, 0, 400, 100)).iter().all(|v| *v == 0));
        // scaled up four times about its top left (the bottom right handle from 60 to 120): at
        // 40..120, what lies past the bottom edge (100) kept
        let mut e = editor();
        e.set_transform_snapping(false);
        assert!(e.tap_tool(Tool::Pointer));
        drag(&mut e, Vec2::new(60.0, 60.0), Vec2::new(120.0, 120.0));
        e.tap_tool(Tool::Brush);
        // (blended between pixels, its edges spread a pixel or two)
        let past = &layer(&e).pixels;
        let b = past.content_bounds();
        assert!((b.x0 - 40).abs() <= 2 && (b.y1 - 120).abs() <= 2, "{b:?}");
        assert_eq!(past.pixel_at(110, 110), BLACK);
    }

    #[test]
    fn handles_scale_about_the_opposite_handle_and_the_turn_is_about_the_middle() {
        let mut e = editor();
        e.set_transform_snapping(false);
        e.tap_tool(Tool::Pointer);
        // the bottom right corner (60, 60) to (80, 80): twice the size about the top left (40, 40)
        drag(&mut e, Vec2::new(60.0, 60.0), Vec2::new(80.0, 80.0));
        e.tap_tool(Tool::Brush);
        assert!(!e.has_selection());
        let px = &layer(&e).pixels;
        assert_eq!(px.pixel(45, 45), RED);
        assert_eq!(px.pixel(78, 78), BLACK);
        assert_eq!(px.pixel(81, 50)[3], 0);
        // the layer itself never moved
        assert!(layer(&e).transform.is_identity());
        e.undo();
        e.tap_tool(Tool::Pointer);
        // the rotation handle (50, 110) round to (-10, 50): a quarter turn about (50, 50); the red
        // corner goes from the top left to the top right
        drag(&mut e, Vec2::new(50.0, 110.0), Vec2::new(-10.0, 50.0));
        e.tap_tool(Tool::Brush);
        assert_eq!(layer(&e).pixels.pixel(57, 42), RED);
        assert_eq!(layer(&e).pixels.pixel(42, 42), BLACK);
    }

    #[test]
    fn flips_turn_the_lifted_pixels_round_their_middle_and_undo_puts_them_back_first() {
        let mut e = editor();
        e.tap_tool(Tool::Pointer);
        assert!(e.flip_layer(true));
        assert!(e.lift_pending());
        // undo while they wait: back where they were, the selection kept
        assert!(e.undo());
        assert!(!e.lift_pending() && e.has_selection());
        assert!(e.flip_layer(false));
        assert!(e.clear_selection());
        assert_eq!(layer(&e).pixels.pixel(42, 57), RED);
        assert_eq!(layer(&e).pixels.pixel(42, 42), BLACK);
        assert!(layer(&e).transform.is_identity());
    }

    #[test]
    fn the_resizing_filter_takes_whole_pixels_or_blends_them_at_the_drop() {
        let place = |filter: ResizingFilter| {
            let mut e = editor();
            e.set_transform_snapping(false);
            e.set_resizing_filter(filter);
            e.tap_tool(Tool::Pointer);
            drag(&mut e, Vec2::new(50.0, 50.0), Vec2::new(60.5, 50.0));
            e.clear_selection();
            layer(&e).pixels.pixel(50, 50)
        };
        // half a pixel along: nearest keeps it whole, bilinear half covers it
        assert_eq!(place(ResizingFilter::Nearest)[3], 255);
        assert_eq!(place(ResizingFilter::Bilinear)[3], 128);
    }

    #[test]
    fn the_trash_with_a_selection_clears_the_selected_pixels_and_lets_it_go() {
        let mut e = editor();
        // a dot outside what the second tap will select (after it: the selection is its rectangle)
        e.tap_tool(Tool::Pointer);
        if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(0)) {
            l.pixels.paste(100, 80, 2, 2, &BLACK.repeat(4));
        }
        assert!(e.trash_shown(None));
        assert!(e.trash(None));
        assert_eq!(layer(&e).pixels.pixel(50, 50)[3], 0);
        assert_eq!(layer(&e).pixels.pixel(100, 80), BLACK);
        // the drawing stays, the selection goes; one undo puts both back
        assert!(e.current_drawing().is_some() && !e.has_selection());
        assert!(e.undo());
        assert_eq!(layer(&e).pixels.pixel(50, 50), BLACK);
        assert!(e.has_selection());
    }

    #[test]
    fn perspective_moves_the_box_s_corners_one_by_one() {
        let mut e = editor();
        e.set_transform_snapping(false);
        e.tap_tool(Tool::Pointer);
        assert!(e.set_scaling_mode(ScalingMode::Perspective));
        let g = e.transform_gizmo().unwrap();
        // the corners and the sides' middles, no rotation handle
        assert_eq!(g.handles.len(), 8);
        assert!(g.box_shown && !g.rotation_shown && g.warp_points.is_empty());
        // the bottom right corner (60, 60) pulled to (80, 80)
        drag(&mut e, Vec2::new(60.0, 60.0), Vec2::new(80.0, 80.0));
        let g = e.transform_gizmo().unwrap();
        assert!((g.corners[2].x - 80.0).abs() < 1e-3 && (g.corners[2].y - 80.0).abs() < 1e-3);
        assert_eq!((g.corners[0].x, g.corners[0].y), (40.0, 40.0));
        assert!(e.lift_pending());
        {
            // shown bent, as drawn where it goes on the layer
            let f = e.render_frame();
            assert_eq!(f.leaves().len(), 2);
            assert_eq!(f.leaves()[1].pixels.pixel(75, 75), BLACK);
        }
        e.tap_tool(Tool::Brush);
        assert_eq!(layer(&e).pixels.pixel(75, 75), BLACK);
        assert_eq!(layer(&e).pixels.pixel(42, 42), RED);
        assert_eq!(layer(&e).pixels.pixel(45, 75)[3], 0);
        // the mode goes back to Uniform with the pixels dropped
        assert_eq!(e.scaling_mode(), ScalingMode::Uniform);
    }

    #[test]
    fn perspective_side_handles_move_both_corners_of_their_side_snapped_and_a_fold_is_refused() {
        let mut e = editor();
        e.set_transform_snapping(false);
        e.tap_tool(Tool::Pointer);
        assert!(e.set_scaling_mode(ScalingMode::Perspective));
        let at = |e: &mut Editor, i: usize| {
            let g = e.transform_gizmo().unwrap();
            (g.handles[i].x, g.handles[i].y)
        };
        let corner = |e: &mut Editor, i: usize| {
            let g = e.transform_gizmo().unwrap();
            (g.corners[i].x.round(), g.corners[i].y.round())
        };
        // round from the top left: the top side's middle, then the right side's
        assert_eq!((at(&mut e, 0), at(&mut e, 1), at(&mut e, 3)), ((40.0, 40.0), (50.0, 40.0), (60.0, 50.0)));
        // the right side's handle pulled 15 right: both right corners go with it
        drag(&mut e, Vec2::new(60.0, 50.0), Vec2::new(75.0, 50.0));
        assert_eq!((corner(&mut e, 1), corner(&mut e, 2)), ((75.0, 40.0), (75.0, 60.0)));
        assert_eq!((corner(&mut e, 0), corner(&mut e, 3)), ((40.0, 40.0), (40.0, 60.0)));
        assert_eq!(at(&mut e, 3), (75.0, 50.0));
        // the top left corner dragged past the bottom right would fold the box: not taken
        drag(&mut e, Vec2::new(40.0, 40.0), Vec2::new(90.0, 90.0));
        assert_eq!(corner(&mut e, 0), (40.0, 40.0));
        // with the magnet on, the bottom side's handle 3 px short of the canvas's bottom edge (100)
        // lands on it: both bottom corners there
        e.set_transform_snapping(true);
        drag(&mut e, Vec2::new(57.5, 60.0), Vec2::new(57.5, 97.0));
        assert_eq!((corner(&mut e, 2).1, corner(&mut e, 3).1), (100.0, 100.0));
        assert_eq!(corner(&mut e, 1), (75.0, 40.0));
    }

    #[test]
    fn warp_points_bend_the_box_and_undo_flattens_it_first() {
        let mut e = editor();
        e.set_transform_snapping(false);
        e.tap_tool(Tool::Pointer);
        assert!(e.set_scaling_mode(ScalingMode::Warp));
        let g = e.transform_gizmo().unwrap();
        assert_eq!(g.warp_points.len(), 16);
        assert!(g.handles.is_empty() && !g.box_shown && !g.rotation_shown);
        // the edges and the lines at the thirds, across and down
        assert_eq!(g.warp_lines.len(), 8);
        assert!((g.warp_points[5].x - (40.0 + 20.0 / 3.0)).abs() < 1e-3);
        // the top left point (40, 40) pulled to (30, 30): the corner follows it
        drag(&mut e, Vec2::new(40.0, 40.0), Vec2::new(30.0, 30.0));
        let g = e.transform_gizmo().unwrap();
        assert!((g.warp_points[0].x - 30.0).abs() < 1e-3 && (g.warp_points[0].y - 30.0).abs() < 1e-3);
        // undo while it waits: flat again
        assert!(e.undo());
        assert!(!e.lift_pending());
        drag(&mut e, Vec2::new(40.0, 40.0), Vec2::new(30.0, 30.0));
        assert!(e.clear_selection());
        assert_eq!(layer(&e).pixels.pixel(32, 32), RED);
        assert_eq!(layer(&e).pixels.pixel(55, 55), BLACK);
    }

    #[test]
    fn a_layer_without_a_selection_asks_then_selects_round_its_content_to_bend_it() {
        let mut e = editor();
        assert!(e.scaling_mode_usable(ScalingMode::Warp));
        assert!(!e.set_scaling_mode(ScalingMode::Perspective));
        assert!(e.warp_prompt().is_some_and(|p| p.edit_contents));
        // no: nothing changes
        assert!(!e.answer_warp_prompt(crate::editor::WarpAnswer::Cancel));
        assert!(e.warp_prompt().is_none());
        assert_eq!(e.scaling_mode(), ScalingMode::Uniform);
        // Edit Layer Contents: the content selected (as the second tap would), the corners framing it
        e.set_scaling_mode(ScalingMode::Perspective);
        assert!(e.answer_warp_prompt(crate::editor::WarpAnswer::EditLayerContents));
        assert_eq!(e.scaling_mode(), ScalingMode::Perspective);
        assert!(e.has_selection());
        let g = e.transform_gizmo().unwrap();
        assert_eq!((g.corners[0].x, g.corners[0].y, g.corners[2].x, g.corners[2].y), (40.0, 40.0, 60.0, 60.0));
        e.set_transform_snapping(false);
        drag(&mut e, Vec2::new(60.0, 40.0), Vec2::new(70.0, 30.0));
        e.tap_tool(Tool::Brush);
        assert_eq!(layer(&e).pixels.pixel(66, 36), BLACK);
        assert_eq!(e.scaling_mode(), ScalingMode::Uniform);
    }
}

#[cfg(test)]
#[path = "pixel_edit_tests.rs"]
mod pixel_edit_tests;
