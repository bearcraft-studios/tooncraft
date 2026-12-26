//! Several layers or rows selected at once.
//!
//! Beside the selected row of the timeline and the selected layer of the current drawing, more rows
//! and layers can be selected: a row of the Layers panel or the timeline's layer column swiped to
//! the right joins them (or, already among them, leaves them). A tap selects one row alone, as
//! before; a tap on the selected one opens its menu, whose Lock, Duplicate and Delete (and, for rows,
//! Clear) then act on all of them. Add › Group gathers the selected ones beside the selected one into
//! the new group, a drag of a selected row takes the others along, and the transform tool frames
//! them all in one box.
//!
//! Selecting is no undo step, but each step keeps what was selected and undo brings it back. Setting
//! the frame (unless playing), playback stopping, a tap on another row, and adding, duplicating or
//! deleting rows, layers or drawings drop every set; a tap on another layer drops the layers'.

use crate::editor::Step;
use tooncraft_engine::groups::{self, Drop};
use tooncraft_engine::project::Id;

use super::Editor;
use super::groups::{Entry, LockedGroup, copy_layers, copy_rows};
use super::reorder::LayerList;

/// Where several moved entries land, by the entry they are dropped on (not one of them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DropOn {
    Above(Id),
    Below(Id),
    Into(Id),
    End,
}

impl DropOn {
    fn resolve(self, nest: &[Entry]) -> Option<Drop> {
        let at = |id: Id| nest.iter().position(|e| e.id == id);
        Some(match self {
            DropOn::Above(id) => Drop::Above(at(id)?),
            DropOn::Below(id) => Drop::Below(at(id)?),
            DropOn::Into(id) => Drop::Into(at(id)?),
            DropOn::End => Drop::End,
        })
    }
}

/// Keeps in `set` only what is in `there`, once, and never `primary`.
fn keep(set: &mut Vec<Id>, there: &[Id], primary: Option<Id>) {
    let mut seen = Vec::with_capacity(set.len());
    set.retain(|id| {
        let ok = there.contains(id) && Some(*id) != primary && !seen.contains(id);
        seen.push(*id);
        ok
    });
}

/// Those of `chosen` (places in `nest`, in order) not inside another of them.
fn tops(nest: &[Entry], chosen: &[usize]) -> Vec<usize> {
    chosen.iter().copied().filter(|&i| !groups::ancestors(nest, i).iter().any(|g| chosen.contains(g))).collect()
}

impl Editor {
    /// The selected entry's place in `list`: the current drawing's chosen layer, or the row.
    pub(crate) fn primary_of(&self, list: LayerList) -> usize {
        match list {
            LayerList::DrawingLayers => self.selected_drawing_layer(),
            LayerList::Rows => self.layer,
            LayerList::Bones => self.bone_place(),
            LayerList::Scenes => self.scene,
            // the selected effect's place (none selected: no place)
            LayerList::Effects | LayerList::RowEffects => {
                self.effect_pick.and_then(|id| self.nest_of(list).iter().position(|e| e.id == id)).unwrap_or(usize::MAX)
            }
        }
    }

    /// Those selected beside the selected one (bones never are).
    fn secondary_of(&self, list: LayerList) -> &[Id] {
        match list {
            LayerList::DrawingLayers => &self.secondary_layers,
            LayerList::Rows => &self.secondary_rows,
            LayerList::Effects | LayerList::RowEffects => &self.secondary_effects,
            LayerList::Bones | LayerList::Scenes => &[],
        }
    }

    fn secondary_of_mut(&mut self, list: LayerList) -> Option<&mut Vec<Id>> {
        match list {
            LayerList::DrawingLayers => Some(&mut self.secondary_layers),
            LayerList::Rows => Some(&mut self.secondary_rows),
            LayerList::Effects | LayerList::RowEffects => Some(&mut self.secondary_effects),
            LayerList::Bones | LayerList::Scenes => None,
        }
    }

    /// Whether entry `id` of `list` is selected beside the selected one.
    pub fn is_secondary(&self, list: LayerList, id: Id) -> bool {
        self.secondary_of(list).contains(&id)
    }

    /// Drops every row, layer and drawing selected beside the selection.
    pub(crate) fn clear_secondary(&mut self) {
        if !self.secondary_rows.is_empty() || !self.secondary_layers.is_empty() || !self.secondary_drawings.is_empty() {
            self.clear_secondary_in_step();
            self.changed();
        }
    }

    /// The same inside an undo step (true, to end the step's change with).
    pub(crate) fn clear_secondary_in_step(&mut self) -> bool {
        self.secondary_rows.clear();
        self.secondary_layers.clear();
        self.secondary_drawings.clear();
        true
    }

    /// Keeps the sets to what is there: rows of the scene, layers and drawings of its rows, once
    /// each, never the selected one (the current drawing's chosen layer, the current drawing).
    pub(crate) fn tidy_secondary(&mut self) {
        let rows: Vec<Id> = self.clip().map(|c| c.layers.iter().map(|r| r.id).collect()).unwrap_or_default();
        let row = rows.get(self.layer).copied();
        let drawings = || self.clip().into_iter().flat_map(|c| &c.layers).flat_map(|r| &r.drawings);
        let layers: Vec<Id> = drawings().flat_map(|d| &d.layers).map(|l| l.id).collect();
        let all: Vec<Id> = drawings().map(|d| d.id).collect();
        let current = self.current_drawing();
        let layer = current.and_then(|d| d.layers.get(self.selected_drawing_layer())).map(|l| l.id);
        let drawing = current.map(|d| d.id);
        keep(&mut self.secondary_rows, &rows, row);
        keep(&mut self.secondary_layers, &layers, layer);
        keep(&mut self.secondary_drawings, &all, drawing);
    }

    /// The selected entries of `list` (the selected one and those beside it), their places in it
    /// in order.
    pub(crate) fn chosen(&self, list: LayerList) -> Vec<usize> {
        let nest = self.nest_of(list);
        let primary = self.primary_of(list);
        let set = self.secondary_of(list);
        (0..nest.len()).filter(|&i| i == primary || nest.get(i).is_some_and(|e| set.contains(&e.id))).collect()
    }

    /// The same without those inside a selected group (they go with it).
    pub(crate) fn chosen_tops(&self, list: LayerList) -> Vec<usize> {
        tops(&self.nest_of(list), &self.chosen(list))
    }

    /// What a menu opened on entry `index` acts on: every selected one when it is the selected one,
    /// else it alone.
    pub(super) fn acting_on(&self, list: LayerList, index: usize) -> Vec<usize> {
        if index == self.primary_of(list) { self.chosen(list) } else { vec![index] }
    }

    /// What a menu opened on entry `index` acts on, each once: those inside a group among them go
    /// with it. Their places in order.
    pub(crate) fn acting_tops(&self, list: LayerList, index: usize) -> Vec<usize> {
        tops(&self.nest_of(list), &self.acting_on(list, index))
    }

    /// The selected entries of `list` beside the selected one in its group (it among them), by id
    /// in order: what Add › Group gathers when there are two or more.
    pub(crate) fn chosen_siblings(&self, list: LayerList) -> Vec<Id> {
        let nest = self.nest_of(list);
        let siblings = groups::siblings(&nest, self.primary_of(list));
        self.chosen(list)
            .into_iter()
            .filter(|i| siblings.contains(i))
            .filter_map(|i| nest.get(i).map(|e| e.id))
            .collect()
    }

    /// Entry `id` of `list` swiped to the right: another one joins the selected ones, or leaves
    /// them; the selected one, with others beside it, hands the selection to the topmost of them
    /// (the rest dropped); alone, it stays.
    pub(crate) fn swipe_entry(&mut self, list: LayerList, id: Id) {
        if matches!(list, LayerList::Effects | LayerList::RowEffects) {
            self.swipe_effect(list == LayerList::RowEffects, id);
            return;
        }
        let nest = self.nest_of(list);
        let Some(at) = nest.iter().position(|e| e.id == id) else { return };
        if at != self.primary_of(list) {
            let Some(set) = self.secondary_of_mut(list) else { return };
            match set.iter().position(|s| *s == id) {
                Some(k) => {
                    set.remove(k);
                }
                None => set.push(id),
            }
            self.changed();
            return;
        }
        let set = self.secondary_of(list).to_vec();
        let Some(next) = nest.iter().position(|e| set.contains(&e.id)) else { return };
        match list {
            LayerList::DrawingLayers => self.select_drawing_layer(next),
            LayerList::Rows => self.select_layer(next),
            LayerList::Bones | LayerList::Scenes | LayerList::Effects | LayerList::RowEffects => {}
        }
    }

    // ---- what acts on all of them ----

    /// Locks (or unlocks) entry `index` of `list` and, when it is the selected one, every one
    /// selected beside it. One undo step.
    pub fn lock_chosen(&mut self, list: LayerList, index: usize, locked: bool) -> bool {
        let targets = self.acting_on(list, index);
        self.step(Step::Lock, |e| {
            let mut changed = false;
            for i in targets {
                let slot = match list {
                    LayerList::DrawingLayers => {
                        e.current_drawing_mut().and_then(|d| d.layers.get_mut(i)).map(|l| &mut l.locked)
                    }
                    LayerList::Rows => e.clip_mut().and_then(|c| c.layers.get_mut(i)).map(|r| &mut r.locked),
                    LayerList::Bones | LayerList::Scenes | LayerList::Effects | LayerList::RowEffects => None,
                };
                if let Some(l) = slot {
                    changed |= std::mem::replace(l, locked) != locked;
                }
            }
            changed
        })
    }

    /// Duplicates entry `index` of `list` and, when it is the selected one, every one selected
    /// beside it (a group with what is in it, once), each copy above its original; the selected
    /// one's copy is selected. One undo step.
    pub fn duplicate_chosen(&mut self, list: LayerList, index: usize) -> bool {
        let mut targets = self.acting_on(list, index);
        if list == LayerList::Rows {
            // the camera is never copied (a scene has one)
            let rows = self.clip().map(|c| c.layers.as_slice()).unwrap_or_default();
            if targets.len() > 1 {
                targets.retain(|&k| !rows.get(k).is_some_and(|r| r.is_camera()));
            }
        }
        if targets.len() <= 1 {
            return match list {
                LayerList::DrawingLayers => self.duplicate_drawing_layer(index),
                LayerList::Rows => self.duplicate_layer(index),
                LayerList::Bones | LayerList::Scenes | LayerList::Effects | LayerList::RowEffects => false,
            };
        }
        let nest = self.nest_of(list);
        let blocks = tops(&nest, &targets);
        let primary = nest.get(self.primary_of(list)).map(|e| e.id);
        self.step(Step::Duplicated, |e| {
            let mut chosen = None;
            let mut pairs: Vec<(Id, Id)> = Vec::new();
            // from the bottom up, so the places above stay where they are
            for &t in blocks.iter().rev() {
                let end = groups::block_end(&nest, t);
                let copied: Option<Vec<Id>> = match list {
                    LayerList::DrawingLayers => {
                        let Some(block) = e.current_drawing().and_then(|d| d.layers.get(t..end)).map(<[_]>::to_vec)
                        else {
                            continue;
                        };
                        let copies = copy_layers(&mut e.project, &block);
                        let found = block
                            .iter()
                            .zip(&copies)
                            .filter(|(o, _)| Some(o.id) == primary)
                            .map(|(_, c)| c.id)
                            .collect();
                        e.current_drawing_mut().map(|d| {
                            d.layers.splice(t..t, copies);
                            found
                        })
                    }
                    LayerList::Rows => {
                        let Some(block) = e.clip().and_then(|c| c.layers.get(t..end)).map(<[_]>::to_vec) else {
                            continue;
                        };
                        let copies = copy_rows(&mut e.project, &block);
                        pairs.extend(block.iter().zip(&copies).map(|(o, c)| (o.id, c.id)));
                        let found = block
                            .iter()
                            .zip(&copies)
                            .filter(|(o, _)| Some(o.id) == primary)
                            .map(|(_, c)| c.id)
                            .collect();
                        e.clip_mut().map(|c| {
                            c.layers.splice(t..t, copies);
                            found
                        })
                    }
                    LayerList::Bones | LayerList::Scenes | LayerList::Effects | LayerList::RowEffects => None,
                };
                if let Some(id) = copied.and_then(|c| c.first().copied()) {
                    chosen = Some(id);
                }
            }
            if let Some(clip) = e.clip_mut().filter(|_| list == LayerList::Rows) {
                crate::editor::link_duplicates(clip, &pairs);
            }
            if let Some(k) = chosen.and_then(|id| e.nest_of(list).iter().position(|n| n.id == id)) {
                e.set_primary_in_step(list, k);
            }
            e.clear_secondary_in_step()
        })
    }

    /// Deletes entry `index` of `list` and, when it is the selected one, every one selected beside
    /// it (groups with what is in them); a drawing keeps a layer and a scene a row, so nothing goes
    /// when all would. The selection goes to what is now where the selected one was. One undo step.
    pub fn delete_chosen(&mut self, list: LayerList, index: usize) -> bool {
        let targets = self.acting_on(list, index);
        if targets.len() <= 1 {
            return match list {
                LayerList::DrawingLayers => self.delete_drawing_layer(index),
                LayerList::Rows => self.delete_layer(index),
                LayerList::Bones | LayerList::Scenes | LayerList::Effects | LayerList::RowEffects => false,
            };
        }
        let nest = self.nest_of(list);
        let gone: Vec<usize> = tops(&nest, &targets).into_iter().flat_map(|t| t..groups::block_end(&nest, t)).collect();
        if gone.len() >= nest.len() {
            return false;
        }
        let primary = self.primary_of(list);
        let above = (0..primary).filter(|i| !gone.contains(i)).count();
        let done = self.step(Step::Deleted, |e| {
            // rows leave the transform hierarchy with what followed them
            if list == LayerList::Rows
                && let Some(c) = e.clip_mut()
            {
                let ids: Vec<Id> = gone.iter().filter_map(|&i| c.layers.get(i).map(|r| r.id)).collect();
                c.drop_from_hierarchy(&ids);
            }
            for &i in gone.iter().rev() {
                match list {
                    LayerList::DrawingLayers => {
                        if let Some(d) = e.current_drawing_mut().filter(|d| i < d.layers.len()) {
                            d.layers.remove(i);
                        }
                    }
                    LayerList::Rows => {
                        if let Some(c) = e.clip_mut().filter(|c| i < c.layers.len()) {
                            c.layers.remove(i);
                        }
                    }
                    LayerList::Bones | LayerList::Scenes | LayerList::Effects | LayerList::RowEffects => {}
                }
            }
            let last = e.nest_of(list).len().saturating_sub(1);
            e.set_primary_in_step(list, above.min(last));
            e.clear_secondary_in_step()
        });
        if done {
            self.clamp_place();
        }
        done
    }

    /// Clears every drawing of row `index` and, when it is the selected one, of every row selected
    /// beside it (groups of rows are left; see `clear_drawn`). One undo step.
    pub fn clear_chosen_rows(&mut self, index: usize) -> bool {
        let targets = self.acting_on(LayerList::Rows, index);
        self.step(Step::RowCleared, |e| {
            let mut had = false;
            for i in targets {
                let Some(r) = e.clip_mut().and_then(|c| c.layers.get_mut(i)).filter(|r| r.holds_drawings()) else {
                    continue;
                };
                for l in r.drawings.iter_mut().flat_map(|d| d.layers.iter_mut()) {
                    had |= super::clear_drawn(l);
                }
            }
            had
        })
    }

    /// Makes entry `k` of `list` the selected one, inside a step (a new row: its top layer).
    fn set_primary_in_step(&mut self, list: LayerList, k: usize) {
        match list {
            LayerList::DrawingLayers => self.drawing_layer = k,
            LayerList::Rows => {
                if self.layer != k {
                    self.drawing_layer = 0;
                }
                self.layer = k;
            }
            LayerList::Bones | LayerList::Scenes | LayerList::Effects | LayerList::RowEffects => {}
        }
    }

    /// Moves entry `from` of `list` (with what is in it) to `to`, inside a step; its new place.
    fn move_block_in(&mut self, list: LayerList, from: usize, to: Drop) -> Option<usize> {
        match list {
            LayerList::DrawingLayers => groups::move_block(&mut self.current_drawing_mut()?.layers, from, to),
            LayerList::Rows => groups::move_block(&mut self.clip_mut()?.layers, from, to),
            LayerList::Bones | LayerList::Scenes | LayerList::Effects | LayerList::RowEffects => None,
        }
    }

    /// Moves the entries of `list` with ids `group`'s ids (in order) into group `group`, at its top
    /// in their order, inside a step; the groups they left and the new one follow their content.
    pub(crate) fn gather_in_step(&mut self, list: LayerList, group: Id, ids: &[Id]) {
        let nest = self.nest_of(list);
        let mut homes: Vec<Id> = vec![group];
        homes.extend(ids.iter().filter_map(|id| {
            let i = nest.iter().position(|e| e.id == *id)?;
            groups::parent(&nest, i).and_then(|g| nest.get(g)).map(|g| g.id)
        }));
        // the bottom one first: each goes to the group's top, above those already in
        for id in ids.iter().rev() {
            let nest = self.nest_of(list);
            let (Some(from), Some(g)) =
                (nest.iter().position(|e| e.id == *id), nest.iter().position(|e| e.id == group))
            else {
                continue;
            };
            self.move_block_in(list, from, Drop::Into(g));
        }
        if let Some(k) = self.nest_of(list).iter().position(|e| e.id == group) {
            self.set_primary_in_step(list, k);
        }
        self.recentre_homes(list, &homes);
    }

    /// The groups with ids `homes` follow their content.
    fn recentre_homes(&mut self, list: LayerList, homes: &[Id]) {
        let nest = self.nest_of(list);
        let gs: Vec<usize> = homes.iter().filter_map(|id| nest.iter().position(|n| n.id == *id)).collect();
        match list {
            LayerList::DrawingLayers => self.recentre_layer_groups(&gs),
            LayerList::Rows => self.recentre_row_groups(&gs),
            LayerList::Bones | LayerList::Scenes | LayerList::Effects | LayerList::RowEffects => false,
        };
    }

    /// Moves the entries of `list` with ids `ids` (each with what is in it; in the list's order) to
    /// `to`, keeping their order, as one undo step; the selection stays on what it was on. Leaving
    /// or joining a locked group moves nothing: the group comes back.
    pub(crate) fn move_entries(&mut self, list: LayerList, ids: &[Id], to: DropOn) -> Result<bool, LockedGroup> {
        // effects: moved in their layer's list (they have no groups)
        if matches!(list, LayerList::Effects | LayerList::RowEffects) {
            return Ok(self.move_effects(list == LayerList::RowEffects, ids, to));
        }
        let nest = self.nest_of(list);
        // a scene: moved in the scenes' list (they have no groups)
        if list == LayerList::Scenes {
            let (Some(id), Some(from)) =
                (ids.first(), ids.first().and_then(|id| nest.iter().position(|e| e.id == *id)))
            else {
                return Ok(false);
            };
            let others: Vec<Id> = nest.iter().map(|e| e.id).filter(|e| e != id).collect();
            let to = match to {
                DropOn::Above(on) => others.iter().position(|e| *e == on),
                DropOn::Below(on) => others.iter().position(|e| *e == on).map(|k| k + 1),
                DropOn::Into(_) => None,
                DropOn::End => Some(others.len()),
            };
            return Ok(to.is_some_and(|to| self.move_scene(from, to)));
        }
        let new = to.resolve(&nest).and_then(|d| groups::drop_parent(&nest, d)).and_then(|(p, _)| p);
        let mut homes: Vec<Id> = Vec::new();
        for id in ids {
            let Some(from) = nest.iter().position(|e| e.id == *id) else { continue };
            let old = groups::parent(&nest, from);
            if let Some(g) = [old, new].into_iter().flatten().find_map(|g| nest.get(g).filter(|e| e.locked)) {
                return Err(LockedGroup { list, id: g.id, why: super::groups::Refused::GroupLocked });
            }
            homes.extend(old.and_then(|g| nest.get(g)).map(|g| g.id));
        }
        let chosen = nest.get(self.primary_of(list)).map(|e| e.id);
        // above an entry (or last of all) top first; below one or into a group bottom first, each
        // going where the one before went
        let order: Vec<Id> = match to {
            DropOn::Above(_) | DropOn::End => ids.to_vec(),
            DropOn::Below(_) | DropOn::Into(_) => ids.iter().rev().copied().collect(),
        };
        Ok(self.step(Step::OrderChanged, |e| {
            let mut moved = false;
            for id in &order {
                let nest = e.nest_of(list);
                let (Some(from), Some(drop)) = (nest.iter().position(|n| n.id == *id), to.resolve(&nest)) else {
                    continue;
                };
                moved |= e.move_block_in(list, from, drop).is_some();
            }
            if !moved {
                return false;
            }
            let nest = e.nest_of(list);
            if let Some(k) = nest.iter().position(|n| Some(n.id) == chosen) {
                e.set_primary_in_step(list, k);
            }
            homes.extend(ids.iter().filter_map(|id| {
                let i = nest.iter().position(|n| n.id == *id)?;
                groups::parent(&nest, i).and_then(|g| nest.get(g)).map(|g| g.id)
            }));
            e.recentre_homes(list, &homes);
            true
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tooncraft_engine::project::Project;

    /// An editor whose drawing has layers A (top) to D, A selected, and rows R1 (top) to R3, R1
    /// selected.
    fn editor() -> Editor {
        let mut p = Project::new("t", 64, 64, 24);
        let mut rows = Vec::new();
        for name in ["R1", "R2", "R3"] {
            let mut row = p.new_animation_layer(name);
            let mut d = p.new_drawing(1, 4);
            d.layers = ["A", "B", "C", "D"].iter().map(|n| p.new_drawing_layer(n)).collect();
            row.drawings = vec![d];
            rows.push(row);
        }
        if let Some(c) = p.scenes.first_mut() {
            c.layers = rows;
        }
        Editor::new(p)
    }

    fn layer_names(e: &Editor) -> Vec<String> {
        e.drawing_layers().iter().map(|l| l.name.clone()).collect()
    }

    fn row_names(e: &Editor) -> Vec<String> {
        e.timeline().rows.iter().map(|r| r.name.clone()).collect()
    }

    fn id_of(e: &Editor, list: LayerList, name: &str) -> Id {
        e.nest_of(list).iter().find(|n| n.name == name).map_or(0, |n| n.id)
    }

    fn swipe(e: &mut Editor, list: LayerList, name: &str) {
        let id = id_of(e, list, name);
        e.swipe_entry(list, id);
    }

    fn secondary_layers(e: &Editor) -> Vec<String> {
        e.drawing_layers().iter().filter(|l| l.secondary).map(|l| l.name.clone()).collect()
    }

    #[test]
    fn a_swipe_adds_a_row_beside_the_selection_and_another_takes_it_out() {
        let mut e = editor();
        let list = LayerList::DrawingLayers;
        swipe(&mut e, list, "C");
        swipe(&mut e, list, "B");
        assert_eq!(secondary_layers(&e), ["B", "C"]);
        assert!(e.drawing_layers().first().is_some_and(|l| l.selected && !l.secondary));
        swipe(&mut e, list, "C");
        assert_eq!(secondary_layers(&e), ["B"]);
        // the selected one alone stays selected; with others, the topmost of them takes over
        let mut lone = editor();
        swipe(&mut lone, list, "A");
        assert_eq!(lone.selected_drawing_layer(), 0);
        swipe(&mut e, list, "D");
        swipe(&mut e, list, "A");
        assert_eq!(e.selected_drawing_layer(), 1);
        assert!(secondary_layers(&e).is_empty());
        // rows the same; layers and rows are kept apart
        swipe(&mut e, list, "C");
        swipe(&mut e, LayerList::Rows, "R3");
        assert_eq!(secondary_layers(&e), ["C"]);
        assert_eq!(e.timeline().rows.iter().filter(|r| r.secondary).count(), 1);
    }

    #[test]
    fn taps_frames_and_new_layers_drop_the_sets_and_undo_brings_them_back() {
        let mut e = editor();
        swipe(&mut e, LayerList::DrawingLayers, "B");
        swipe(&mut e, LayerList::Rows, "R2");
        // a tap on another layer drops the layers only
        e.select_drawing_layer(2);
        assert!(secondary_layers(&e).is_empty());
        assert!(e.timeline().rows.iter().any(|r| r.secondary));
        // setting the frame, even to the same one, drops them all
        swipe(&mut e, LayerList::DrawingLayers, "B");
        e.go_to_frame(1);
        assert!(secondary_layers(&e).is_empty() && !e.timeline().rows.iter().any(|r| r.secondary));
        // adding a layer drops them; undo brings them back with the step
        swipe(&mut e, LayerList::DrawingLayers, "D");
        assert!(e.add_drawing_layer());
        assert!(secondary_layers(&e).is_empty());
        assert!(e.undo());
        assert_eq!(secondary_layers(&e), ["D"]);
        // a tap on another row drops everything
        e.select_layer(1);
        assert!(secondary_layers(&e).is_empty());
    }

    #[test]
    fn the_menu_locks_duplicates_and_deletes_every_selected_layer() {
        let mut e = editor();
        let list = LayerList::DrawingLayers;
        swipe(&mut e, list, "C");
        assert!(e.lock_chosen(list, 0, true));
        let locked: Vec<bool> = e.drawing_layers().iter().map(|l| l.locked).collect();
        assert_eq!(locked, [true, false, true, false]);
        // the menu of another layer than the selected one acts on it alone
        assert!(e.lock_chosen(list, 1, true));
        assert_eq!(e.drawing_layers().iter().filter(|l| l.locked).count(), 3);
        assert!(e.duplicate_chosen(list, 0));
        assert_eq!(layer_names(&e), ["A", "A", "B", "C", "C", "D"]);
        assert_eq!(e.selected_drawing_layer(), 0);
        assert!(secondary_layers(&e).is_empty());
        assert!(e.undo());
        assert_eq!(secondary_layers(&e), ["C"]);
        assert!(e.delete_chosen(list, 0));
        assert_eq!(layer_names(&e), ["B", "D"]);
        assert_eq!(e.drawing_layers().iter().find(|l| l.selected).map(|l| l.name.clone()).as_deref(), Some("B"));
        // rows: delete and clear on the set; never every row
        let mut e = editor();
        swipe(&mut e, LayerList::Rows, "R2");
        swipe(&mut e, LayerList::Rows, "R3");
        assert!(!e.delete_chosen(LayerList::Rows, 0));
        e.swipe_entry(LayerList::Rows, id_of(&e, LayerList::Rows, "R3"));
        assert!(e.delete_chosen(LayerList::Rows, 0));
        assert_eq!(row_names(&e), ["R3"]);
    }

    #[test]
    fn add_group_gathers_the_selected_layers_beside_the_selected_one() {
        let mut e = editor();
        let list = LayerList::DrawingLayers;
        e.select_drawing_layer(1);
        swipe(&mut e, list, "D");
        swipe(&mut e, list, "A");
        assert!(e.add_layer_group());
        let shape: Vec<(String, u32)> = e.drawing_layers().iter().map(|l| (l.name.clone(), l.depth)).collect();
        let want = [("Group", 0), ("A", 1), ("B", 1), ("D", 1), ("C", 0)];
        assert_eq!(shape, want.map(|(n, d)| (n.to_owned(), d)));
        assert!(e.drawing_layers().first().is_some_and(|l| l.selected));
        assert!(secondary_layers(&e).is_empty());
        // one undo step puts it all back
        assert!(e.undo());
        assert_eq!(layer_names(&e), ["A", "B", "C", "D"]);
        // rows the same
        swipe(&mut e, LayerList::Rows, "R3");
        assert!(e.add_row_group());
        let rows: Vec<(String, u32)> = e.timeline().rows.iter().map(|r| (r.name.clone(), r.depth)).collect();
        let want = [("Group", 0), ("R1", 1), ("R3", 1), ("R2", 0)];
        assert_eq!(rows, want.map(|(n, d)| (n.to_owned(), d)));
    }

    #[test]
    fn several_rows_move_together_in_their_order() {
        let mut e = editor();
        let list = LayerList::DrawingLayers;
        let (a, c, d) = (id_of(&e, list, "A"), id_of(&e, list, "C"), id_of(&e, list, "D"));
        assert_eq!(e.move_entries(list, &[a, c], DropOn::Below(d)), Ok(true));
        assert_eq!(layer_names(&e), ["B", "D", "A", "C"]);
        assert_eq!(e.selected_drawing_layer(), 2);
        assert!(e.undo());
        let b = id_of(&e, list, "B");
        assert_eq!(e.move_entries(list, &[c, d], DropOn::Above(b)), Ok(true));
        assert_eq!(layer_names(&e), ["A", "C", "D", "B"]);
        assert_eq!(e.move_entries(list, &[a, c], DropOn::End), Ok(true));
        assert_eq!(layer_names(&e), ["D", "B", "A", "C"]);
    }
}
