//! Binding layers to bones, for a rig on a group (of layers or of rows) or a row: which of what it
//! holds each bone bends.
//!
//! The Bone Bindings page (the rig's Edit Bone Bindings row) lists the rig's layer and what it
//! holds (a group's members, a row's current drawing's layers, a group of rows' rows and theirs),
//! groups folding on the page alone. With a bone selected (on the canvas) each row shows how the
//! bone stands with it: bound to it, bending it through a layer round it or because nothing is
//! bound, or not; a tap binds the layer to the bone or lets it go, Reset lets all of them go (each
//! one undo step). While the page is open the canvas outlines the bone's bound layers.
//!
//! The bone menu's Edit Bone Binding does it on the canvas instead: only that bone shows, a tap
//! picks the layer under it (one the rig reaches; its name shown) and outlines it, a tap on that
//! layer again opens a menu binding it (or, for a rig on a row or group of rows, its row) to the
//! bone or letting it go, or calling it off; either ends it.

use crate::editor::Step;
use std::borrow::Cow;
use std::collections::HashMap;

use tooncraft_engine::bones::bind::{self, InScene};
use tooncraft_engine::geom::{Affine, IRect, Vec2};
use tooncraft_engine::groups;
use tooncraft_engine::project::{Clip, Drawing, DrawingLayer, Id};
use tooncraft_engine::projfile::Kind;

use super::bone_tool::{LINE_WIDTH, RigHost};
use super::transform::{GizmoPoint, GizmoPolyline, TransformAction, TransformMenu, TransformMenuItem};
use super::{Editor, Tool};

/// The page's words over the list while no bone is selected.
pub const PICK_A_BONE: &str = "Tap a bone on the canvas to choose the layers it bends.";
/// The outline round the layer picked on the canvas, and round the layers the bone is bound to.
pub const PICKED_OUTLINE: u32 = 0x4D9DBF;
pub const BOUND_OUTLINE: u32 = 0xE3BA29;
/// The binding menu's width, with one binding row and with two.
const MENU_WIDTH: f32 = 220.0;
const WIDE_MENU_WIDTH: f32 = 320.0;

/// How the selected bone stands with a layer of the Bone Bindings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum BindingState {
    /// Bound to it (drawn as a selected row).
    Bound,
    /// Bending it all the same: bound to a layer round it, or bound to nothing while it isn't
    /// (drawn as a row selected beside the selected one).
    Pulled,
    /// Leaving it alone.
    Free,
}

/// A row of the Bone Bindings page: the layer (its id), its name, how deep it sits under the rig's
/// layer, whether it holds others (a triangle folds them on the page), whether they are folded,
/// whether it is a row of the timeline (else a drawing's layer), and how the bone stands with it.
/// A drawing's layer shows its thumbnail (as in the Layers panel; [`Editor::bone_binding_thumbnail`]),
/// `thumbnail` changing whenever it would; a row shows none.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BoneBindingRow {
    pub id: u64,
    pub name: String,
    pub depth: u32,
    pub holds: bool,
    pub folded: bool,
    pub row: bool,
    pub state: BindingState,
    pub thumbnail: Option<u64>,
}

/// The Bone Bindings page: the selected bone's name (none: the page asks for one, `prompt`),
/// whether Reset works, and the rows.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BoneBindingsPage {
    pub bone: Option<String>,
    pub prompt: String,
    pub reset: bool,
    pub rows: Vec<BoneBindingRow>,
}

/// Edit Bone Binding on the canvas: the rig, its bone, the layer picked, and where its menu opened
/// (screen pixels).
#[derive(Clone, Debug, PartialEq)]
struct OnCanvas {
    effect: Id,
    bone: usize,
    layer: Option<Id>,
    menu: Option<Vec2>,
}

/// The binding page's and the canvas's state.
#[derive(Clone, Debug, Default)]
pub(crate) struct BindState {
    /// The Bone Bindings page is open, and the groups folded on it.
    page: bool,
    folded: HashMap<Id, bool>,
    canvas: Option<OnCanvas>,
}

/// Where a layer the page lists sits: a row of the scene, or layer `layer` of row `row`'s
/// current drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Row(usize),
    Layer { row: usize, layer: usize },
}

impl Editor {
    /// The rig whose bindings can be edited: the one the bone tool works on, on a group or a row.
    fn binding_rig(&self) -> Option<RigHost> {
        if self.tool != Tool::Bone {
            return None;
        }
        let host = self.rig_host()?;
        let binds = host.row
            || self
                .current_drawing()
                .and_then(|d| d.layers.get(self.selected_drawing_layer()))
                .is_some_and(|l| l.is_group());
        binds.then_some(host)
    }

    /// Whether the rig's bones can be bound to layers (it is on a group or a row): its cards'
    /// Edit Bone Bindings row and the bone menu's Edit Bone Binding.
    pub(super) fn rig_binds(&self) -> bool {
        self.binding_rig().is_some()
    }

    /// The rig's layer's id.
    fn host_id(&self, host: RigHost) -> Option<Id> {
        if host.row {
            Some(self.clip()?.layers.get(self.layer)?.id)
        } else {
            Some(self.current_drawing()?.layers.get(self.selected_drawing_layer())?.id)
        }
    }

    /// The UUIDs of the layer at `place` and of those round it, nearest first.
    fn chain_of(&self, clip: &Clip, place: Place) -> Vec<String> {
        let times = clip.row_times(self.frame);
        match place {
            Place::Layer { row, layer } => {
                let Some(d) = self.drawing_shown(clip, row) else { return Vec::new() };
                InScene { clip, times: &times, row, drawing: d, layer }.chain(&self.project.file)
            }
            Place::Row(r) => std::iter::once(r)
                .chain(groups::ancestors(&clip.layers, r).into_iter().rev())
                .filter_map(|k| clip.layers.get(k).map(|x| self.project.file.uuid(Kind::Object, x.id)))
                .collect(),
        }
    }

    /// The drawing row `row` of `clip` shows at the current frame.
    fn drawing_shown<'c>(&self, clip: &'c Clip, row: usize) -> Option<&'c tooncraft_engine::project::Drawing> {
        let r = clip.layers.get(row)?;
        r.drawings.get(r.drawing_at(self.frame)?)
    }

    /// What the page lists, top first: the rig's layer, then what it holds (folded groups' members
    /// left out), each with its place and depth under the rig's layer.
    fn binding_places(&self, host: RigHost) -> Vec<(Place, usize)> {
        let Some(clip) = self.clip() else { return Vec::new() };
        let folded = |id: Id| self.bb.folded.get(&id).copied().unwrap_or(false);
        let mut out = Vec::new();
        // a drawing's layers `range` of row `r`, `base` deep for its top level
        let layers =
            |r: usize, range: std::ops::Range<usize>, top: usize, base: usize, out: &mut Vec<(Place, usize)>| {
                let Some(d) = self.drawing_shown(clip, r) else { return };
                let mut i = range.start;
                while i < range.end {
                    let Some(l) = d.layers.get(i) else { break };
                    out.push((Place::Layer { row: r, layer: i }, base + l.depth.saturating_sub(top)));
                    i = if l.is_group() && folded(l.id) { groups::block_end(&d.layers, i) } else { i + 1 };
                }
            };
        if host.row {
            let r = self.layer;
            let Some(row) = clip.layers.get(r) else { return out };
            out.push((Place::Row(r), 0));
            if folded(row.id) {
                return out;
            }
            if row.is_group() {
                let end = groups::block_end(&clip.layers, r);
                let mut k = r + 1;
                while k < end {
                    let Some(x) = clip.layers.get(k) else { break };
                    let depth = x.depth.saturating_sub(row.depth);
                    out.push((Place::Row(k), depth));
                    if folded(x.id) {
                        k = if x.is_group() { groups::block_end(&clip.layers, k) } else { k + 1 };
                        continue;
                    }
                    if x.holds_drawings()
                        && let Some(d) = self.drawing_shown(clip, k)
                    {
                        layers(k, 0..d.layers.len(), 0, depth + 1, &mut out);
                    }
                    k += 1;
                }
            } else if let Some(d) = self.drawing_shown(clip, r) {
                layers(r, 0..d.layers.len(), 0, 1, &mut out);
            }
        } else {
            let g = self.selected_drawing_layer();
            let Some(group) = self.current_drawing().and_then(|d| d.layers.get(g)) else { return out };
            out.push((Place::Layer { row: self.layer, layer: g }, 0));
            if !folded(group.id) {
                let end = self.current_drawing().map_or(g + 1, |d| groups::block_end(&d.layers, g));
                layers(self.layer, g + 1..end, group.depth + 1, 1, &mut out);
            }
        }
        out
    }

    /// The selected bone of the rig being bound, and the rig.
    fn binding_bone(&self) -> Option<(RigHost, usize)> {
        Some((self.binding_rig()?, self.selected_bone()?))
    }

    // ---- the page ----

    /// The rig's Edit Bone Bindings row pushed the page.
    pub fn open_bone_bindings(&mut self) {
        if self.binding_rig().is_some() && !self.bb.page {
            self.bb.page = true;
            self.bb.canvas = None;
            self.changed();
        }
    }

    /// The page went away: the canvas no longer outlines the bone's layers.
    pub fn close_bone_bindings(&mut self) {
        if std::mem::take(&mut self.bb.page) {
            self.changed();
        }
    }

    /// The Bone Bindings page while it is open (none once the rig can't be bound).
    pub fn bone_bindings_page(&self) -> Option<BoneBindingsPage> {
        if !self.bb.page {
            return None;
        }
        let host = self.binding_rig()?;
        let (rig, _) = self.rig_of_host(host)?;
        let clip = self.clip()?;
        let bone = self.selected_bone().and_then(|i| Some((i, rig.bones.get(i)?)));
        let mut rows = Vec::new();
        if let Some((i, b)) = bone {
            for (place, depth) in self.binding_places(host) {
                let (id, name, holds, row, thumbnail) = match place {
                    Place::Row(r) => {
                        let Some(x) = clip.layers.get(r) else { continue };
                        let holds = x.is_group() || self.drawing_shown(clip, r).is_some_and(|d| !d.layers.is_empty());
                        (x.id, x.name.clone(), holds, true, None)
                    }
                    Place::Layer { row, layer } => {
                        let Some(d) = self.drawing_shown(clip, row) else { continue };
                        let Some(l) = d.layers.get(layer) else { continue };
                        (l.id, l.name.clone(), l.is_group(), false, Some(self.layer_thumbnail_version(d, layer)))
                    }
                };
                let uuid = self.project.file.uuid(Kind::Object, id);
                let state = if b.bound_layers.contains(&uuid) {
                    BindingState::Bound
                } else if bind::pulls(rig, &self.chain_of(clip, place)).get(i).copied().unwrap_or(false) {
                    BindingState::Pulled
                } else {
                    BindingState::Free
                };
                let folded = holds && self.bb.folded.get(&id).copied().unwrap_or(false);
                rows.push(BoneBindingRow { id, name, depth: depth as u32, holds, folded, row, state, thumbnail });
            }
        }
        Some(BoneBindingsPage {
            bone: bone.map(|(_, b)| b.name.clone()),
            prompt: PICK_A_BONE.to_owned(),
            reset: bone.is_some(),
            rows,
        })
    }

    /// The thumbnail of the page's drawing layer `id` (in the drawing its row shows), `width` x
    /// `height` pixels.
    pub fn bone_binding_thumbnail(&self, id: Id, width: u32, height: u32) -> Option<Vec<u8>> {
        let (d, i) = self.binding_layer(id)?;
        super::layer_thumbnail(d, i, width, height)
    }

    /// The drawing holding the page's drawing layer `id` (the one its row shows), and its place there.
    pub(crate) fn binding_layer(&self, id: Id) -> Option<(&Drawing, usize)> {
        let clip = self.clip()?;
        (0..clip.layers.len()).find_map(|r| {
            let d = self.drawing_shown(clip, r)?;
            Some((d, d.layers.iter().position(|l| l.id == id)?))
        })
    }

    /// A group's (or row's) triangle on the page: what it holds folded away or shown (the page's
    /// own folding: the Layers panel's and the timeline's are left as they are).
    pub fn fold_bone_binding_row(&mut self, id: Id, folded: bool) {
        if self.bb.folded.get(&id).copied().unwrap_or(false) != folded {
            self.bb.folded.insert(id, folded);
            self.changed();
        }
    }

    /// Binds layer `id` to the selected bone, or lets it go when it is bound: one undo step.
    pub fn toggle_bone_binding(&mut self, id: Id) -> bool {
        let Some((host, i)) = self.binding_bone() else { return false };
        let uuid = self.project.file.uuid(Kind::Object, id);
        self.step(Step::BoneBinding, |e| {
            e.edit_rig(host, |rig, _| {
                let Some(b) = rig.bones.get_mut(i) else { return false };
                match b.bound_layers.iter().position(|u| *u == uuid) {
                    Some(k) => {
                        b.bound_layers.remove(k);
                    }
                    None => b.bound_layers.push(uuid),
                }
                true
            })
        })
    }

    /// The page's Reset (and the bone menu's Reset Bone Binding): every layer the selected bone is
    /// bound to let go, one undo step; Edit Bone Binding ends.
    pub fn reset_bone_bindings(&mut self) -> bool {
        let Some((host, i)) = self.binding_bone() else { return false };
        self.bb.canvas = None;
        let done = self.step(Step::BoneBinding, |e| {
            e.edit_rig(host, |rig, _| {
                rig.bones.get_mut(i).is_some_and(|b| !std::mem::take(&mut b.bound_layers).is_empty())
            })
        });
        self.changed();
        done
    }

    // ---- on the canvas ----

    /// The bone menu's Edit Bone Binding on bone `i`: only it shows, taps pick layers.
    pub(super) fn edit_bone_binding(&mut self, i: usize) -> bool {
        let Some(host) = self.binding_rig() else { return false };
        self.select_bone(Some(i));
        self.bb.canvas = Some(OnCanvas { effect: host.effect, bone: i, layer: None, menu: None });
        self.changed();
        true
    }

    /// Edit Bone Binding under way (for the rig and bone still shown).
    fn on_canvas(&self) -> Option<&OnCanvas> {
        let host = self.binding_rig()?;
        self.bb.canvas.as_ref().filter(|c| c.effect == host.effect && Some(c.bone) == self.selected_bone())
    }

    /// Whether Edit Bone Binding takes the bone tool's taps (and leaves its drags alone).
    pub(super) fn binding_on_canvas(&self) -> bool {
        self.on_canvas().is_some()
    }

    /// The bone shown alone while binding on the canvas.
    pub(super) fn binding_bone_only(&self) -> Option<usize> {
        self.on_canvas().map(|c| c.bone)
    }

    /// Ends Edit Bone Binding; whether it was under way.
    pub(super) fn end_bone_binding(&mut self) -> bool {
        self.bb.canvas.take().is_some()
    }

    /// The shown layer under screen point `at` (the top one with something drawn there), with its
    /// place.
    pub(super) fn layer_under(&self, clip: &Clip, at: Vec2) -> Option<(Id, usize, usize)> {
        let to_canvas = self.view.to_screen().inverse()?;
        let p = to_canvas.apply(at);
        let times = clip.row_times(self.frame);
        for (r, (row, time)) in clip.layers.iter().zip(&times).enumerate() {
            let Some(time) = time.as_ref() else { continue };
            if groups::hidden_by(&clip.layers, r, |x| !x.visible) {
                continue;
            }
            let Some(d) = row.drawings.iter().find(|d| d.covers(time.frame)) else { continue };
            let local = i64::from(time.frame) - i64::from(d.start);
            for (i, l) in d.layers.iter().enumerate() {
                if l.is_group() || groups::hidden_by(&d.layers, i, |x: &DrawingLayer| !x.visible) {
                    continue;
                }
                let world = self.effects.world(row, l, time, local, clip.fps, self.effects_shown());
                let Some(back) = world.inverse() else { continue };
                let q = back.apply(p);
                let shown = self.effects.get(l.id).unwrap_or(&l.pixels);
                let (x, y) = (q.x.floor(), q.y.floor());
                if x >= 0.0
                    && y >= 0.0
                    && x < shown.width() as f32
                    && y < shown.height() as f32
                    && shown.pixel(x as u32, y as u32)[3] > 0
                {
                    return Some((l.id, r, i));
                }
            }
        }
        None
    }

    /// A tap at screen point `at` while binding on the canvas: the layer under it picked (when the
    /// rig reaches it; its name shown), or, on the layer picked, the binding menu opened.
    pub(super) fn binding_tap(&mut self, at: Vec2) {
        let Some(host) = self.binding_rig() else { return };
        let Some(hid) = self.host_id(host) else { return };
        let Some(clip) = self.clip() else { return };
        let under = self.layer_under(clip, at).filter(|(id, _, _)| bind::reaches(clip, hid, *id));
        let picked = self.on_canvas().and_then(|c| c.layer);
        let name = under.and_then(|(_, r, i)| {
            let l = self.drawing_shown(clip, r)?.layers.get(i)?;
            Some(if l.is_group() { format!("Group {}", l.name) } else { l.name.clone() })
        });
        let Some(c) = self.bb.canvas.as_mut() else { return };
        match under {
            Some((id, _, _)) if picked == Some(id) => c.menu = Some(at),
            Some((id, _, _)) => {
                c.layer = Some(id);
                c.menu = None;
                self.notice = name.map(Cow::Owned);
            }
            None => {
                c.layer = None;
                c.menu = None;
            }
        }
        self.changed();
    }

    /// The row of the layer picked on the canvas, when a rig on a row or a group of rows binds it
    /// (and it isn't the row itself).
    fn picked_row(&self, layer: Id) -> Option<Id> {
        let host = self.binding_rig()?;
        if !host.row {
            return None;
        }
        let clip = self.clip()?;
        clip.layers.iter().find(|r| r.drawings.iter().any(|d| d.layers.iter().any(|l| l.id == layer))).map(|r| r.id)
    }

    /// The binding menu, while it is open: the picked layer's row (for a rig on a row or a group of
    /// rows) and the layer itself bound or let go, or called off.
    pub(super) fn binding_menu(&self) -> Option<TransformMenu> {
        let c = self.on_canvas()?;
        let (layer, at) = (c.layer?, c.menu?);
        let host = self.binding_rig()?;
        let b = self.rig_of_host(host)?.0.bones.get(c.bone)?;
        let bound = |id: Id| b.bound_layers.contains(&self.project.file.uuid(Kind::Object, id));
        let item = |action, label: &str| TransformMenuItem { action, label: label.to_owned() };
        let mut items = Vec::new();
        let row = self.picked_row(layer);
        if let Some(r) = row {
            items.push(if bound(r) {
                item(TransformAction::BoneBindRow, "Unbind Animation Layer from Bone")
            } else {
                item(TransformAction::BoneBindRow, "Bind Animation Layer to Bone")
            });
        }
        let label = match (row.is_some(), bound(layer)) {
            (true, false) => "Bind Drawing Layer to Bone",
            (true, true) => "Unbind Drawing Layer from Bone",
            (false, false) => "Bind to Bone",
            (false, true) => "Unbind from Bone",
        };
        items.push(item(TransformAction::BoneBindLayer, label));
        items.push(item(TransformAction::BoneBindCancel, "Cancel"));
        let at = at * (1.0 / self.viewport.density.max(1e-3));
        let width = if row.is_some() { WIDE_MENU_WIDTH } else { MENU_WIDTH };
        Some(TransformMenu { x: at.x, y: at.y, width, groups: vec![items] })
    }

    /// Does the binding menu's `action`; Edit Bone Binding ends whatever it was. Whether it was
    /// one of the menu's.
    pub(super) fn binding_action(&mut self, action: TransformAction) -> Option<bool> {
        if !matches!(
            action,
            TransformAction::BoneBindRow | TransformAction::BoneBindLayer | TransformAction::BoneBindCancel
        ) {
            return None;
        }
        let layer = self.on_canvas().and_then(|c| c.layer);
        let target = match action {
            TransformAction::BoneBindRow => layer.and_then(|l| self.picked_row(l)),
            TransformAction::BoneBindLayer => layer,
            _ => None,
        };
        let done = target.is_some_and(|id| self.toggle_bone_binding(id));
        self.end_bone_binding();
        self.changed();
        Some(done)
    }

    /// Closes the binding menu; whether it was open.
    pub(super) fn close_binding_menu(&mut self) -> bool {
        self.bb.canvas.as_mut().is_some_and(|c| c.menu.take().is_some())
    }

    // ---- outlines ----

    /// The outlines the bone tool draws round layers (interface units): while binding on the
    /// canvas, the picked layer's and those the bone is bound to; while the page is open, those
    /// the selected bone is bound to.
    pub(super) fn binding_outlines(&self) -> Vec<GizmoPolyline> {
        let picked = self.on_canvas().and_then(|c| c.layer);
        if picked.is_none() && self.on_canvas().is_none() && !self.bb.page {
            return Vec::new();
        }
        let Some((host, i)) = self.binding_bone() else { return Vec::new() };
        let Some(b) = self.rig_of_host(host).and_then(|(r, _)| r.bones.get(i)) else { return Vec::new() };
        let Some(clip) = self.clip() else { return Vec::new() };
        let mut out = Vec::new();
        if let Some(id) = picked {
            out.extend(self.outline(clip, id, PICKED_OUTLINE));
        }
        for uuid in &b.bound_layers {
            let Some(id) = self.id_of(clip, uuid) else { continue };
            if Some(id) != picked {
                out.extend(self.outline(clip, id, BOUND_OUTLINE));
            }
        }
        out
    }

    /// The layer, group or row of `clip` with file UUID `uuid`.
    fn id_of(&self, clip: &Clip, uuid: &str) -> Option<Id> {
        let ids = &self.project.file;
        let is = |id: Id| ids.uuid(Kind::Object, id) == uuid;
        for r in &clip.layers {
            if is(r.id) {
                return Some(r.id);
            }
            for l in r.drawings.iter().flat_map(|d| &d.layers) {
                if is(l.id) {
                    return Some(l.id);
                }
            }
        }
        None
    }

    /// The box round what layer, group or row `id` shows at the current frame, carried to the
    /// screen (interface units), as a closed line in `colour`.
    fn outline(&self, clip: &Clip, id: Id, colour: u32) -> Option<GizmoPolyline> {
        let times = clip.row_times(self.frame);
        let fps = clip.fps;
        let content = |l: &DrawingLayer| l.content_bounds();
        // the box and the map from its space to the canvas
        let (b, m): ([f32; 4], Affine) = if let Some(g) = clip.layers.iter().position(|r| r.id == id) {
            let row = clip.layers.get(g)?;
            let time = times.get(g)?.as_ref()?;
            if row.is_group() {
                (
                    clip.row_group_bounds(g, self.frame, self.effects_shown(), |_, l| content(l))?,
                    row.group_matrix_in(time, self.effects_shown()),
                )
            } else {
                let d = self.drawing_shown(clip, g)?;
                let local = i64::from(time.frame) - i64::from(d.start);
                let mut b: Option<[f32; 4]> = None;
                for l in d.layers.iter().filter(|l| !l.is_group()) {
                    let world = self.effects.world(row, l, time, local, fps, self.effects_shown());
                    grow(&mut b, world, content(l));
                }
                (b?, Affine::IDENTITY)
            }
        } else {
            let (r, d, i) = clip.layers.iter().enumerate().find_map(|(r, _)| {
                let d = self.drawing_shown(clip, r)?;
                Some((r, d, d.layers.iter().position(|l| l.id == id)?))
            })?;
            let (row, time) = (clip.layers.get(r)?, times.get(r)?.as_ref()?);
            let local = i64::from(time.frame) - i64::from(d.start);
            let l = d.layers.get(i)?;
            if l.is_group() {
                let b = d.group_bounds(i, local, fps, self.effects_shown(), content)?;
                (b, row.world_at(l, time, local, fps, self.effects_shown()))
            } else {
                let r = content(l);
                if r.is_empty() {
                    return None;
                }
                let b = [r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32];
                (b, self.effects.world(row, l, time, local, fps, self.effects_shown()))
            }
        };
        let to = m.then(self.view.to_screen());
        let density = self.viewport.density.max(1e-3);
        let [x0, y0, x1, y1] = b;
        let points = [(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)]
            .map(|(x, y)| to.apply(Vec2::new(x, y)) * (1.0 / density))
            .map(|p| GizmoPoint { x: p.x, y: p.y })
            .to_vec();
        Some(GizmoPolyline { points, width: LINE_WIDTH, colour })
    }
}

/// Grows the box `b` to take in rectangle `r` carried by `m`.
fn grow(b: &mut Option<[f32; 4]>, m: Affine, r: IRect) {
    if r.is_empty() {
        return;
    }
    for (x, y) in [(r.x0, r.y0), (r.x1, r.y0), (r.x0, r.y1), (r.x1, r.y1)] {
        let c = m.apply(Vec2::new(x as f32, y as f32));
        if !c.is_finite() {
            continue;
        }
        *b = Some(match *b {
            None => [c.x, c.y, c.x, c.y],
            Some([x0, y0, x1, y1]) => [x0.min(c.x), y0.min(c.y), x1.max(c.x), y1.max(c.y)],
        });
    }
}

#[cfg(test)]
mod tests;
