//! Groups in the Layers panel (of the current drawing's layers) and in the timeline (of rows): what
//! the lists show of them, moving entries in and out of them, and a locked group asking to be
//! unlocked first.

use crate::editor::Step;
use std::collections::HashMap;
use tooncraft_engine::bones::rename_bindings;
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::groups::{Group, Nested};
use tooncraft_engine::project::{AnimationLayer, DrawingLayer, Id, Project};
use tooncraft_engine::projfile::{FileIds, Kind};
use tooncraft_engine::transform::Transform;

use super::Editor;
use super::reorder::LayerList;

/// What a new group is called (every one: no number).
pub const GROUP_NAME: &str = "Group";

/// Where a new entry goes in `list` with entry `selected` chosen: at the top of it when it is an
/// open group, else right above it, beside it (its place and depth).
pub(crate) fn place_new<T: Nested>(list: &[T], selected: usize) -> (usize, usize) {
    match list.get(selected) {
        // one past the last: the timeline's paper row selected, the new one goes right above it
        None if selected == list.len() => (selected, 0),
        None => (0, 0),
        Some(e) if e.is_group() && !e.is_collapsed() => (selected + 1, e.depth() + 1),
        Some(e) => (selected, e.depth()),
    }
}

/// The file names `file` gives objects `ids` (what bones bound to them name), by id.
pub(crate) fn names_of(file: &FileIds, ids: impl Iterator<Item = Id>) -> HashMap<Id, String> {
    ids.map(|id| (id, file.uuid(Kind::Object, id))).collect()
}

/// The ids of rows `rows` and of their drawings' layers.
pub(crate) fn row_ids(rows: &[AnimationLayer]) -> impl Iterator<Item = Id> + '_ {
    rows.iter().flat_map(|r| std::iter::once(r.id).chain(r.drawings.iter().flat_map(|d| d.layers.iter().map(|l| l.id))))
}

/// Each original's file name (as `names` gives it) and its copy's (as `file` does), for the
/// (original, copy) `pairs` named.
fn renamed(file: &FileIds, names: &HashMap<Id, String>, pairs: &[(Id, Id)]) -> HashMap<String, String> {
    pairs.iter().filter_map(|(o, c)| Some((names.get(o)?.clone(), file.uuid(Kind::Object, *c)))).collect()
}

/// Copies of drawing layers (a group and what is in it), with new ids, their transparency unlocked;
/// a rig among them bound to one of them bound to its copy instead.
pub(crate) fn copy_layers(p: &mut Project, layers: &[DrawingLayer]) -> Vec<DrawingLayer> {
    let names = names_of(&p.file, layers.iter().map(|l| l.id));
    copy_layers_named(p, layers, &names)
}

/// As [`copy_layers`], the originals named as `names` gives (those of the project they were copied
/// in).
pub(crate) fn copy_layers_named(
    p: &mut Project,
    layers: &[DrawingLayer],
    names: &HashMap<Id, String>,
) -> Vec<DrawingLayer> {
    let mut copies: Vec<DrawingLayer> = layers
        .iter()
        .map(|l| {
            let mut copy = DrawingLayer { id: p.new_id(), alpha_lock: false, ..l.clone() };
            p.renew_effects(&mut copy.effects);
            copy
        })
        .collect();
    let pairs: Vec<(Id, Id)> = layers.iter().zip(&copies).map(|(o, c)| (o.id, c.id)).collect();
    let renamed = renamed(&p.file, names, &pairs);
    for c in &mut copies {
        rename_bindings(&mut c.effects, &renamed);
    }
    copies
}

/// Copies of rows (a group and what is in it), their drawings too, with new ids; a rig among them
/// bound to one of them or to a layer of their drawings bound to its copy instead.
pub(crate) fn copy_rows(p: &mut Project, rows: &[AnimationLayer]) -> Vec<AnimationLayer> {
    let names = names_of(&p.file, row_ids(rows));
    copy_rows_named(p, rows, &names)
}

/// As [`copy_rows`], the originals named as `names` gives (those of the project they were copied
/// in).
pub(crate) fn copy_rows_named(
    p: &mut Project,
    rows: &[AnimationLayer],
    names: &HashMap<Id, String>,
) -> Vec<AnimationLayer> {
    let mut copies: Vec<AnimationLayer> = rows
        .iter()
        .map(|r| {
            let drawings = r.drawings.iter().map(|d| p.copy_drawing(d)).collect();
            let mut copy = AnimationLayer { id: p.new_id(), drawings, ..r.clone() };
            p.renew_effects(&mut copy.effects);
            copy
        })
        .collect();
    let mut pairs = Vec::new();
    for (o, c) in rows.iter().zip(&copies) {
        pairs.push((o.id, c.id));
        for (od, cd) in o.drawings.iter().zip(&c.drawings) {
            pairs.extend(od.layers.iter().zip(&cd.layers).map(|(a, b)| (a.id, b.id)));
        }
    }
    let renamed = renamed(&p.file, names, &pairs);
    for c in &mut copies {
        rename_bindings(&mut c.effects, &renamed);
        for l in c.drawings.iter_mut().flat_map(|d| d.layers.iter_mut()) {
            rename_bindings(&mut l.effects, &renamed);
        }
    }
    copies
}

/// A locked group a move would have left or joined, a locked or hidden row drawings were dragged
/// from, or a locked or hidden layer or row an edit was refused for: the alert asks to unlock it (or
/// show it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LockedGroup {
    pub list: LayerList,
    pub id: Id,
    pub why: Refused,
}

/// Why a move or an edit was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// A locked group would have been left or joined.
    GroupLocked,
    /// Drawings were dragged from a locked row, or a hidden one.
    RowLocked,
    RowHidden,
    /// A layer or row to be changed (or added to) is locked, or hidden.
    Locked,
    Hidden,
    /// The background was painted on: it holds only a color.
    Paper,
    /// The smudge was pressed on a layer it can't smear: a text, a symbol, a group.
    NeedsPixels,
}

/// One entry of a list as it nests.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Entry {
    pub id: Id,
    pub depth: usize,
    pub group: Option<Group>,
    pub locked: bool,
    pub name: String,
}

impl Nested for Entry {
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
}

impl Editor {
    /// The entries of `list` as they nest, the top one first.
    pub(crate) fn nest_of(&self, list: LayerList) -> Vec<Entry> {
        match list {
            LayerList::DrawingLayers => self.current_drawing().map_or_else(Vec::new, |d| {
                d.layers
                    .iter()
                    .map(|l| Entry { id: l.id, depth: l.depth, group: l.group, locked: l.locked, name: l.name.clone() })
                    .collect()
            }),
            LayerList::Rows => self.clip().map_or_else(Vec::new, |c| {
                c.layers
                    .iter()
                    .map(|r| Entry { id: r.id, depth: r.depth, group: r.group, locked: r.locked, name: r.name.clone() })
                    .collect()
            }),
            LayerList::Bones => self.bone_entries(),
            LayerList::Scenes => self
                .project
                .scenes
                .iter()
                .map(|c| Entry { id: c.id, depth: 0, group: None, locked: false, name: c.name.clone() })
                .collect(),
            LayerList::Effects | LayerList::RowEffects => {
                self.effect_list(list == LayerList::RowEffects).map_or_else(Vec::new, |l| {
                    l.iter()
                        .map(|e| Entry { id: e.id, depth: 0, group: None, locked: false, name: e.name.clone() })
                        .collect()
                })
            }
        }
    }

    /// Whether layer `index` of the current drawing can be merged onto the one under it.
    pub fn can_merge_down(&self, index: usize) -> bool {
        self.current_drawing().is_some_and(|d| super::merges_down(&d.layers, index))
    }

    /// Adds a group to the current drawing (inside the selected layer when it is an open group, at
    /// its top; else right above it), and selects it. With layers selected beside the selected one
    /// in its group, the group goes right above it and they all move into it, in their order. One
    /// undo step. On an empty frame, a drawing is made there first as Add Drawing makes one, and
    /// the group goes above its layer.
    pub fn add_layer_group(&mut self) -> bool {
        let gathered = self.chosen_siblings(LayerList::DrawingLayers);
        let gathering = gathered.len() >= 2;
        self.step(Step::NewGroup, |e| {
            if e.current_drawing_index().is_none() && !e.drawing_here_in_step(false) {
                return false;
            }
            let at = e.selected_drawing_layer();
            let mut group = e.project.new_layer_group(GROUP_NAME);
            let id = group.id;
            let Some(d) = e.current_drawing_mut() else { return false };
            let (place, depth) = match d.layers.get(at) {
                Some(l) if gathering => (at, l.depth),
                _ => place_new(&d.layers, at),
            };
            group.depth = depth;
            d.layers.insert(place.min(d.layers.len()), group);
            e.drawing_layer = place;
            if gathering {
                e.gather_in_step(LayerList::DrawingLayers, id, &gathered);
            }
            e.clear_secondary_in_step()
        })
    }

    /// Adds a group of rows (inside the selected row when it is an open group, at its top; else
    /// right above it), placed about the canvas's middle, and selects it. With rows selected beside
    /// the selected one in its group, the group goes right above it and they all move into it, in
    /// their order. One undo step.
    pub fn add_row_group(&mut self) -> bool {
        let gathered = self.chosen_siblings(LayerList::Rows);
        let gathering = gathered.len() >= 2;
        self.step(Step::NewGroup, |e| {
            let (w, h) = e.canvas_size();
            let mut group = e.project.new_row_group(GROUP_NAME);
            group.transform = Transform::still_at(Vec2::new(w as f32 / 2.0, h as f32 / 2.0));
            let id = group.id;
            let at = e.layer;
            let Some(clip) = e.clip_mut() else { return false };
            let (place, depth) = match clip.layers.get(at) {
                Some(r) if gathering => (at, r.depth),
                _ => place_new(&clip.layers, at),
            };
            group.depth = depth;
            clip.layers.insert(place.min(clip.layers.len()), group);
            e.layer = place;
            e.drawing_layer = 0;
            if gathering {
                e.gather_in_step(LayerList::Rows, id, &gathered);
            }
            e.clear_secondary_in_step()
        })
    }

    /// Folds group `index` of `list` away in the list (or opens it). Not an undo step, but kept
    /// with the project.
    pub fn set_group_collapsed(&mut self, list: LayerList, index: usize, collapsed: bool) -> bool {
        let group = match list {
            LayerList::DrawingLayers => {
                self.current_drawing_mut().and_then(|d| d.layers.get_mut(index)).and_then(|l| l.group.as_mut())
            }
            LayerList::Rows => self.clip_mut().and_then(|c| c.layers.get_mut(index)).and_then(|r| r.group.as_mut()),
            LayerList::Bones | LayerList::Scenes | LayerList::Effects | LayerList::RowEffects => None,
        };
        let Some(g) = group.filter(|g| g.collapsed != collapsed) else { return false };
        g.collapsed = collapsed;
        self.changed();
        true
    }

    /// Each group's folding in the open project, by its id.
    pub(crate) fn foldings(&self) -> Vec<(Id, bool)> {
        let mut out = Vec::new();
        for clip in self.project.scenes.iter().chain(self.project.symbols.iter().map(|s| &*s.clip)) {
            for r in &clip.layers {
                out.extend(r.group.map(|g| (r.id, g.collapsed)));
                for l in r.drawings.iter().flat_map(|d| &d.layers) {
                    out.extend(l.group.map(|g| (l.id, g.collapsed)));
                }
            }
        }
        out
    }

    /// Folds each group as `foldings` says (undo leaves the folding as it is).
    pub(crate) fn refold(&mut self, foldings: &[(Id, bool)]) {
        let want = |id: Id| foldings.iter().find(|(f, _)| *f == id).map(|(_, c)| *c);
        let fold = |id: Id, g: &mut Option<Group>| {
            if let (Some(g), Some(c)) = (g.as_mut(), want(id)) {
                g.collapsed = c;
            }
        };
        let refold = |clip: &mut tooncraft_engine::project::Clip| {
            for r in &mut clip.layers {
                fold(r.id, &mut r.group);
                for l in r.drawings.iter_mut().flat_map(|d| d.layers.iter_mut()) {
                    fold(l.id, &mut l.group);
                }
            }
        };
        // (a symbol clip only where a group of it folds otherwise: the others stay shared)
        let differs = |id: Id, g: &Option<Group>| g.is_some_and(|g| want(id).is_some_and(|c| c != g.collapsed));
        let refolds = |clip: &tooncraft_engine::project::Clip| {
            clip.layers.iter().any(|r| {
                differs(r.id, &r.group) || r.drawings.iter().flat_map(|d| &d.layers).any(|l| differs(l.id, &l.group))
            })
        };
        self.project.scenes.iter_mut().for_each(&refold);
        let changing: Vec<usize> = (0..self.project.symbols.len())
            .filter(|&i| self.project.symbols.get(i).is_some_and(|s| refolds(&s.clip)))
            .collect();
        if changing.is_empty() {
            return;
        }
        for i in changing {
            if let Some(s) = self.project.symbols.get_mut(i) {
                refold(&mut s.clip);
            }
        }
    }

    /// The locked group (or locked or hidden row or layer) a move or an edit was refused for: its
    /// name, what kind of layer it is, and why, for the alert.
    pub fn locked_prompt(&self) -> Option<(String, &'static str, Refused)> {
        let locked = self.locked_prompt?;
        if locked.list == LayerList::Rows && self.is_paper_id(locked.id) {
            return Some((self.clip()?.paper.name.clone(), "Animation Layer", locked.why));
        }
        let name = self.nest_of(locked.list).into_iter().find(|e| e.id == locked.id)?.name;
        let kind = match locked.list {
            LayerList::DrawingLayers => {
                let layer = self.current_drawing().and_then(|d| d.layers.iter().find(|l| l.id == locked.id));
                match layer {
                    Some(l) if l.is_vector() => "Vector Layer",
                    Some(l) if l.is_symbol() => "Symbol Layer",
                    Some(l) if l.is_path() => "Path Layer",
                    Some(l) if l.is_text() => "Text Layer",
                    Some(l) if !l.is_group() => "Pixel Layer",
                    _ => "Group Layer",
                }
            }
            LayerList::Rows => "Animation Layer",
            LayerList::Bones => "Bone",
            LayerList::Scenes => "Scene",
            LayerList::Effects | LayerList::RowEffects => "Effect",
        };
        Some((name, kind, locked.why))
    }

    /// The alert's answer: unlock the group, row or layer (or show it, rasterize it, or go to a row
    /// to draw on; one undo step; the move, the edit or the stroke isn't made again), or leave it.
    pub fn answer_locked_prompt(&mut self, unlock: bool) -> bool {
        let Some(locked) = self.locked_prompt.take() else { return false };
        self.changed();
        if !unlock {
            return false;
        }
        if locked.list == LayerList::Rows && self.is_paper_id(locked.id) {
            return if locked.why == Refused::Paper {
                self.go_to_a_row_to_draw_on()
            } else {
                self.set_paper_locked(false)
            };
        }
        let Some(index) = self.nest_of(locked.list).iter().position(|e| e.id == locked.id) else { return false };
        match (locked.list, locked.why) {
            (LayerList::DrawingLayers, Refused::NeedsPixels) => self.rasterize_layer(index),
            (LayerList::Rows, Refused::RowHidden | Refused::Hidden) => self.set_layer_visible(index, true),
            (LayerList::DrawingLayers, Refused::Hidden) => self.set_drawing_layer_visible(index, true),
            (LayerList::DrawingLayers, _) => self.set_drawing_layer_locked(index, false),
            (LayerList::Rows, _) => self.set_layer_locked(index, false),
            (LayerList::Bones | LayerList::Scenes | LayerList::Effects | LayerList::RowEffects, _) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use tooncraft_engine::geom::Vec2;
    use tooncraft_engine::project::Project;

    use super::*;
    use crate::chrome;
    use crate::editor::Viewport;

    /// An editor on a 200 × 100 canvas with layers A (top), B and C in its drawing, B selected.
    fn editor() -> Editor {
        let mut p = Project::new("g", 200, 100, 24);
        let layers: Vec<_> = ["A", "B", "C"].iter().map(|n| p.new_drawing_layer(n)).collect();
        p.scenes[0].layers[0].drawings[0].layers = layers;
        let mut e = Editor::new(p);
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        e.select_drawing_layer(1);
        e
    }

    /// The panel's rows: each name with its depth.
    fn shown(e: &Editor) -> Vec<(String, u32)> {
        e.drawing_layers().into_iter().map(|l| (l.name, l.depth)).collect()
    }

    fn rows(names: &[(&str, u32)]) -> Vec<(String, u32)> {
        names.iter().map(|(n, d)| ((*n).to_owned(), *d)).collect()
    }

    /// Presses the panel's row `index`, holds it, lifts it and drags it to `y`, from time `t`.
    fn drag(e: &mut Editor, index: usize, y: f32, t: f64) {
        let (r, w) = (chrome::PANEL_ROW, chrome::PANEL_WIDTH);
        let start = Vec2::new(w / 2.0, index as f32 * r + r / 2.0);
        assert!(e.list_press(LayerList::DrawingLayers, index, start, w, 400.0, t));
        e.list_move(start, t + 0.6);
        e.list_move(Vec2::new(w / 2.0, y), t + 0.7);
    }

    #[test]
    fn new_groups_go_above_the_selected_layer_or_into_an_open_group() {
        let mut e = editor();
        assert!(e.add_layer_group());
        assert_eq!(shown(&e), rows(&[("A", 0), ("Group", 0), ("B", 0), ("C", 0)]));
        let g = e.drawing_layers().into_iter().find(|l| l.selected).unwrap();
        assert!(g.group && !g.collapsed && g.kind_label == "Group Layer");
        // the open group chosen: a layer and another group at its top; every group is "Group"
        assert!(e.add_drawing_layer());
        assert_eq!(shown(&e)[2], ("Layer 1".to_owned(), 1));
        e.select_drawing_layer(1);
        assert!(e.add_layer_group());
        assert_eq!(shown(&e)[2], ("Group".to_owned(), 1));
        // folded, a group takes new layers above it; what is in it leaves the list
        e.select_drawing_layer(1);
        assert!(e.set_group_collapsed(LayerList::DrawingLayers, 1, true));
        assert_eq!(shown(&e), rows(&[("A", 0), ("Group", 0), ("B", 0), ("C", 0)]));
        assert!(e.add_drawing_layer());
        assert_eq!(shown(&e)[1], ("Layer 2".to_owned(), 0));
        // each one undo step; folding none, and undo leaves it folded
        assert!(e.undo());
        assert_eq!(shown(&e), rows(&[("A", 0), ("Group", 0), ("B", 0), ("C", 0)]));
        assert!(e.undo());
        assert!(e.drawing_layers().iter().any(|l| l.collapsed));
    }

    #[test]
    fn a_layer_dragged_over_a_groups_middle_goes_in_at_its_top_and_a_locked_group_asks_first() {
        let (r, w) = (chrome::PANEL_ROW, chrome::PANEL_WIDTH);
        let mut e = editor();
        e.select_drawing_layer(0);
        assert!(e.add_layer_group());
        // Group, A, B, C: C over the group's middle goes in, no room made
        drag(&mut e, 3, r / 2.0, 0.0);
        assert_eq!(e.list_drag(1.5).unwrap().tops, [0.0, r, 2.0 * r, 3.0 * r]);
        assert!(!e.list_release(1.5));
        assert_eq!(shown(&e), rows(&[("Group", 0), ("C", 1), ("A", 0), ("B", 0)]));
        // the picture shrinks into the group's row
        let p = e.list_drag(1.6).unwrap().preview.unwrap();
        assert!(p.width < w && p.height < r);
        assert!(e.list_drag(2.5).is_none());
        // over the top band of a group's row: above it, beside it
        drag(&mut e, 3, 0.1 * r, 10.0);
        e.list_release(10.7);
        assert_eq!(shown(&e), rows(&[("B", 0), ("Group", 0), ("C", 1), ("A", 0)]));
        // locked: nothing goes in or out, and the alert offers to unlock it
        assert!(e.set_drawing_layer_locked(1, true));
        drag(&mut e, 2, 3.0 * r + 40.0, 20.0);
        e.list_release(20.7);
        assert_eq!(shown(&e), rows(&[("B", 0), ("Group", 0), ("C", 1), ("A", 0)]));
        assert_eq!(e.locked_prompt(), Some(("Group".to_owned(), "Group Layer", Refused::GroupLocked)));
        assert!(e.answer_locked_prompt(true));
        assert!(e.locked_prompt().is_none() && !e.drawing_layers()[1].locked);
    }

    #[test]
    fn a_dragged_group_takes_what_is_in_it_along() {
        let r = chrome::PANEL_ROW;
        let mut e = editor();
        e.select_drawing_layer(0);
        assert!(e.add_layer_group() && e.add_drawing_layer());
        assert_eq!(shown(&e), rows(&[("Group", 0), ("Layer 1", 1), ("A", 0), ("B", 0), ("C", 0)]));
        drag(&mut e, 0, 4.0 * r + 40.0, 0.0);
        // its member rides along unseen; the rest close up, room made under C
        let v = e.list_drag(1.5).unwrap();
        assert_eq!(v.riding, [1]);
        assert_eq!(&v.tops[2..], [0.0, r, 2.0 * r]);
        e.list_release(1.5);
        assert_eq!(shown(&e), rows(&[("A", 0), ("B", 0), ("C", 0), ("Group", 0), ("Layer 1", 1)]));
        let chosen = e.drawing_layers().into_iter().find(|l| l.selected).map(|l| l.name);
        assert_eq!(chosen.as_deref(), Some("Layer 1"));
    }

    #[test]
    fn groups_go_whole_and_their_members_mask_and_merge_among_themselves() {
        let mut e = editor();
        e.select_drawing_layer(0);
        assert!(e.add_layer_group() && e.add_drawing_layer());
        // Group, Layer 1 (in it), A, B, C: a duplicate copies it all above it
        assert!(e.duplicate_drawing_layer(0));
        let names: Vec<_> = shown(&e).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["Group", "Layer 1", "Group", "Layer 1", "A", "B", "C"]);
        // the bottom member of a group has nothing beside it under it; a group merges whole
        assert!(!e.can_merge_down(1) && e.can_merge_down(0) && e.can_merge_down(2) && e.can_merge_down(4));
        assert!(!e.layer_mask_menu(1).toggle && e.layer_mask_menu(4).toggle);
        // clearing a group takes what is in it; deleting one takes it all
        assert!(e.clear_drawing_layer(0));
        assert_eq!(shown(&e).len(), 6);
        assert!(e.delete_drawing_layer(1));
        let names: Vec<_> = shown(&e).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["Group", "A", "B", "C"]);
    }

    #[test]
    fn a_group_merges_down_whole_as_it_shows_and_a_layer_merges_onto_a_group() {
        const RED: [u8; 4] = [255, 0, 0, 255];
        const BLUE: [u8; 4] = [0, 0, 255, 255];
        let mut e = editor();
        // A (top), G holding "in" (red over x 0–49, half its opacity), C (blue over x 40–99); B gone
        {
            let d = e.current_drawing_mut().unwrap();
            d.layers[1].pixels.paste(0, 0, 50, 100, &RED.repeat(50 * 100));
            d.layers[1].name = "in".into();
            d.layers[1].opacity = 0.5;
            d.layers[1].depth = 1;
            d.layers[2].pixels.paste(40, 0, 60, 100, &BLUE.repeat(60 * 100));
        }
        let mut g = e.project.new_layer_group("G");
        g.group = Some(tooncraft_engine::groups::Group::default());
        {
            let d = e.current_drawing_mut().unwrap();
            d.layers.insert(1, g);
            d.settle_groups();
        }
        assert_eq!(shown(&e), rows(&[("A", 0), ("G", 0), ("in", 1), ("C", 0)]));
        // the group onto C: one pixel layer named C, the half-red over the blue, the group gone
        assert!(e.can_merge_down(1) && e.merge_down(1));
        assert_eq!(shown(&e), rows(&[("A", 0), ("C", 0)]));
        let l = &e.current_drawing().unwrap().layers[1];
        assert!(!l.is_group() && l.opacity == 1.0);
        assert_eq!(l.pixels.pixel(10, 50), [128, 0, 0, 128]);
        assert_eq!(l.pixels.pixel(45, 50), [128, 0, 128, 255]);
        assert_eq!(l.pixels.pixel(80, 50), BLUE);
        // one undo step back to the group
        e.undo();
        assert_eq!(shown(&e), rows(&[("A", 0), ("G", 0), ("in", 1), ("C", 0)]));
        // a layer clipped to the group merged onto it: kept where the group shows
        {
            let d = e.current_drawing_mut().unwrap();
            d.layers[0].pixels.paste(0, 0, 200, 100, &[0, 255, 0, 255].repeat(200 * 100));
            d.layers[0].masking.clipped = true;
        }
        assert!(e.merge_down(0));
        assert_eq!(shown(&e), rows(&[("G", 0), ("C", 0)]));
        let l = &e.current_drawing().unwrap().layers[0];
        // half the group's red covers x 10, so half the green; nothing past x 49
        assert_eq!(l.pixels.pixel(10, 50), [0, 128, 0, 128]);
        assert_eq!(l.pixels.pixel(120, 50)[3], 0);
        assert_eq!(l.masking, tooncraft_engine::mask::Masking::default());
    }

    #[test]
    fn a_brush_on_a_chosen_group_paints_a_new_layer_in_it() {
        let mut e = editor();
        assert!(e.add_layer_group());
        let v = e.view().to_screen();
        assert!(e.stroke_begin(v.apply(Vec2::new(50.0, 50.0)), 1.0));
        e.stroke_to(v.apply(Vec2::new(150.0, 50.0)), 1.0);
        e.stroke_end();
        let l = e.drawing_layers().into_iter().find(|l| l.selected).unwrap();
        assert_eq!((l.name.as_str(), l.depth, l.group), ("Layer 1", 1, false));
        let d = e.current_drawing().unwrap();
        assert!(!d.layers[l.index as usize].pixels.is_clear());
    }

    #[test]
    fn groups_of_rows_hold_rows_and_take_no_drawings() {
        let mut e = editor();
        assert!(e.add_row_group());
        let t = e.timeline();
        let rows: Vec<_> =
            t.rows.iter().map(|r| (r.name.as_str(), r.group, r.depth, r.span_start, r.span_end)).collect();
        assert_eq!(rows, [("Group", true, 0, 1, 0), ("Layer 1", false, 0, 1, 0)]);
        assert_eq!(e.selected_layer(), 0);
        // nothing to draw on: no drawing, no layers, no stroke, no new drawing
        assert!(e.drawing_layers().is_empty() && !e.add_drawing());
        let v = e.view().to_screen();
        assert!(!e.stroke_begin(v.apply(Vec2::new(50.0, 50.0)), 1.0));
        // a new row goes into it, at its top
        assert!(e.add_layer());
        let rows: Vec<_> = e.timeline().rows.iter().map(|r| (r.name.clone(), r.depth)).collect();
        assert_eq!(rows, [("Group".to_owned(), 0), ("Layer 2".to_owned(), 1), ("Layer 1".to_owned(), 0)]);
        // folded, its rows are not shown
        assert!(e.set_group_collapsed(LayerList::Rows, 0, true));
        assert_eq!(e.timeline().rows.len(), 2);
        assert_eq!(e.timeline().rows[1].index, 2);
    }
}
