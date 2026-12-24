//! The clipboard: what Copy put by for Paste, one kind at a time (copying anything drops what was
//! there before): layers of a drawing (the Layers panel's Copy, the selection tool's Copy and Cut,
//! the keyboard's), drawings (the drawing menu's Copy) or timeline rows (the row menu's Copy, the
//! keyboard's Copy Animation Layer). It stays while other scenes and projects are opened, so what is
//! copied in one pastes in another: leaving the project puts the clips, videos and sounds it shows
//! and plays by with it, and each paste after takes them in again (see [`Stash`]). Copying takes no
//! undo step.
//!
//! Copied layers and rows are kept as they were, top first, a group with what is in it (once, when
//! what is in it was selected too). Pasted, they come in again with new ids and their names, right
//! above the selected layer or row beside it (never into a selected group: above it), in their
//! order; neither is a fill reference any more. A rig among them bound to a copied layer or row is
//! bound to its copy (bones name what they are bound to by its name in the project's file, which a
//! copy and another project name otherwise). Pasted layers go into the current drawing (a new
//! drawing is made on an empty frame first), the top one selected and the transform tool picked;
//! they need the selected row to be a plain row and unlocked. Pasted rows keep their drawings on
//! their frames, the lowest of them selected; the drawing menu's Paste moves a pasted group of rows
//! to start on the current frame. Nothing is scaled to a canvas of another size. Each paste is one
//! undo step.
//!
//! Copied drawings are kept as they were when copied, with their rows' order. Paste puts them right
//! after the current drawing (on the current frame when the selected row has none there), each as
//! far from the first copied one as it was and as long: drawings from one row go to the selected
//! row; from several, each copied row to the row that many places under the selected one as the
//! timeline shows them (a place that is a group or locked, or isn't there, takes none). On each row
//! the first drawing the pasted frames reach and every one after it move later together, just far
//! enough; the magnet and the split option play no part. The current frame then goes to the paste's
//! first frame. One undo step. Paste needs the selected row to be a plain row and unlocked (hidden is
//! fine); otherwise it isn't offered.
//!
//! Duplicate with two drawings or more selected pastes each row's selected drawings again right
//! after the last of them, in the same way, leaving the clipboard as it was; a locked row asks to be
//! unlocked first. The current frame goes to the selected row's first copy.

use crate::editor::Step;
use std::collections::HashMap;
use std::sync::Arc;

use tooncraft_engine::bones::rename_bindings;
use tooncraft_engine::groups::{Nested, block_end};
use tooncraft_engine::moves::retime_group;
use tooncraft_engine::project::{AnimationLayer, Drawing, DrawingLayer, Id, Project};
use tooncraft_engine::projfile::Kind;

use super::groups::{LockedGroup, Refused, copy_layers_named, copy_rows_named, names_of, row_ids};
use super::reorder::LayerList;
use super::{Editor, Tool};

/// The name a picture pasted from another app takes (a free one like it when taken).
pub const PASTED_PICTURE: &str = "Pasted Picture";

/// What Copy put by.
#[derive(Clone, Debug)]
pub(crate) enum Copied {
    /// Layers of a drawing as they were, the top one first, each copied one's depth 0 (what is in
    /// a copied group deeper), pasted as new layers.
    Layers(Vec<DrawingLayer>),
    /// Drawings as they were, each with its row's place among the copied rows (the top one 0), in
    /// time order; `rows` copied rows.
    Drawings { rows: usize, drawings: Vec<(usize, Drawing)> },
    /// Timeline rows as they were, as layers are kept.
    Rows(Vec<AnimationLayer>),
    /// Effects as they were (the Effects card's Copy).
    Effects(Vec<tooncraft_engine::effects::Effect>),
    /// Keys by property (the key menu's and the property row menu's Copy).
    Keys(Vec<super::keys::CopiedKeys>),
    /// Library items with all they need (the Library's Copy and Cut; see `library_clipboard`).
    Library(super::library_clipboard::CopiedItems),
}

/// The frames drawings span: the first one's first frame and the frames from it to the last end.
fn span_of<'a>(drawings: impl Iterator<Item = &'a Drawing> + Clone) -> Option<(u32, u32)> {
    let first = drawings.clone().map(|d| d.start).min()?;
    let last = drawings.map(Drawing::end).max()?;
    Some((first, last.saturating_sub(first) + 1))
}

/// The entries of `list` at places `tops`, each with what is in it, in order, each one's depth
/// counted from 0 (what is in it deeper).
pub(super) fn blocks_of<T: Nested + Clone>(list: &[T], tops: &[usize]) -> Vec<T> {
    let mut out = Vec::new();
    for &t in tops {
        let Some(base) = list.get(t).map(Nested::depth) else { continue };
        for entry in list.get(t..block_end(list, t)).unwrap_or_default() {
            let mut entry = entry.clone();
            entry.set_depth(entry.depth().saturating_sub(base));
            out.push(entry);
        }
    }
    out
}

/// What was copied, put by as the project it was copied in was left (another project opened, or
/// the same one again): the part of that project it needs, its clips (those its symbol layers
/// show, and theirs in turn), videos and sounds; none when it needs none. Until something is
/// copied again, every paste takes that part in afresh, as new clips, videos and sounds of the open
/// project at the top of its Library (named as they were), within the paste's undo step, and the
/// pasted layers show and play them.
#[derive(Clone, Debug)]
pub(crate) struct Stash {
    part: Option<Arc<Project>>,
}

/// A pasted symbol layer whose clip isn't there: a pixel layer of the picture it showed.
fn unlink_symbol(l: &mut DrawingLayer) {
    if l.symbol.take().is_some() && l.blend.is_pass_through() {
        l.blend = tooncraft_engine::blending::NORMAL;
    }
}

/// A pasted layer's links into `project`: with `taken` (the stash's part taken in, by old id) to
/// the clips and sounds taken in; without, to what the project has. A symbol layer whose clip
/// isn't there shows its picture.
fn relink(l: &mut DrawingLayer, taken: Option<&HashMap<Id, Id>>, project: &Project) {
    if let Some(u) = l.symbol.as_mut() {
        match taken {
            Some(map) => match map.get(&u.clip) {
                Some(new) => u.clip = *new,
                None => unlink_symbol(l),
            },
            None if project.symbol(u.clip).is_none() => unlink_symbol(l),
            None => {}
        }
    }
    if let (Some(a), Some(map)) = (l.audio.as_mut(), taken)
        && let Some(new) = map.get(&a.sound)
    {
        a.sound = *new;
    }
}

/// A pasted row's video and what is on it, linked as [`relink`] links layers.
fn relink_row(r: &mut AnimationLayer, taken: Option<&HashMap<Id, Id>>, project: &Project) {
    if let (Some(v), Some(map)) = (r.video.as_mut(), taken)
        && let Some(new) = map.get(v)
    {
        *v = *new;
    }
    for l in r.drawings.iter_mut().flat_map(|d| d.layers.iter_mut()) {
        relink(l, taken, project);
    }
}

/// The clips, videos and sounds copied layers and rows show and play.
fn links_of<'a>(
    layers: impl Iterator<Item = &'a DrawingLayer>,
    rows: &[&'a AnimationLayer],
) -> (Vec<Id>, Vec<Id>, Vec<Id>) {
    let (mut clips, mut sounds) = (Vec::new(), Vec::new());
    let videos: Vec<Id> = rows.iter().filter_map(|r| r.video).collect();
    let on_rows = rows.iter().flat_map(|r| r.drawings.iter()).flat_map(|d| d.layers.iter());
    for l in layers.chain(on_rows) {
        if let Some(u) = &l.symbol {
            clips.push(u.clip);
        }
        if let Some(a) = &l.audio {
            sounds.push(a.sound);
        }
    }
    (clips, videos, sounds)
}

impl Editor {
    /// Puts `copied` on the clipboard (what was there goes, and what was put by with it).
    pub(super) fn put_on_clipboard(&mut self, copied: Copied) {
        // our own copy is newer than a picture copied in another app before it
        if let Some(p) = self.system_picture.as_mut() {
            p.1 = false;
        }
        // what bones bound to the copied rows and layers name them, here
        let ids: Vec<Id> = match &copied {
            Copied::Layers(l) => l.iter().map(|l| l.id).collect(),
            Copied::Drawings { drawings, .. } => {
                drawings.iter().flat_map(|(_, d)| d.layers.iter().map(|l| l.id)).collect()
            }
            Copied::Rows(rows) => row_ids(rows).collect(),
            Copied::Effects(_) | Copied::Keys(_) | Copied::Library(_) => Vec::new(),
        };
        self.clipboard_names = names_of(&self.project.file, ids.into_iter());
        self.clipboard = Some(copied);
        self.clipboard_stash = None;
        self.clipboard_links.clear();
    }

    /// The project is being left: what was copied, unless it was put by already, is put by with
    /// the part of the project it needs (see [`Stash`]).
    pub(super) fn stash_clipboard(&mut self) {
        if self.clipboard_stash.is_some() {
            return;
        }
        let (clips, videos, sounds) = match &self.clipboard {
            None => return,
            Some(Copied::Layers(l)) => links_of(l.iter(), &[]),
            Some(Copied::Drawings { drawings, .. }) => {
                links_of(drawings.iter().flat_map(|(_, d)| d.layers.iter()), &[])
            }
            Some(Copied::Rows(rows)) => links_of(std::iter::empty::<&DrawingLayer>(), &rows.iter().collect::<Vec<_>>()),
            // library items carry what they need already
            Some(Copied::Effects(_) | Copied::Keys(_) | Copied::Library(_)) => (Vec::new(), Vec::new(), Vec::new()),
        };
        let part = self.project.needed_by(&clips, &videos, &sounds);
        let empty = part.clips.is_empty() && part.videos.is_empty() && part.sounds.is_empty();
        let part = (!empty).then(|| Arc::new(self.project.subset_project(&part)));
        self.clipboard_stash = Some(Stash { part });
    }

    /// Within a paste's step: the stash's part taken in, the new ids by the old (none when what
    /// was copied wasn't put by: it pastes into the project it was copied in).
    fn take_in_stash(&mut self) -> Option<HashMap<Id, Id>> {
        let stash = self.clipboard_stash.clone()?;
        Some(match stash.part {
            Some(part) => self.project.merge_mapped(Project::clone(&part), None, 0).1,
            None => HashMap::new(),
        })
    }

    /// The transform hierarchy's parents of rows `rows` (by id) in the open clip, for pasting.
    pub(super) fn row_links(&self, rows: &[AnimationLayer]) -> Vec<(Id, Id)> {
        let Some(c) = self.clip() else { return Vec::new() };
        rows.iter().filter_map(|r| Some((r.id, c.hierarchy.parent_of(r.id)?))).collect()
    }

    /// The copied layers, if layers are what was copied.
    fn copied_layers(&self) -> Option<&[DrawingLayer]> {
        match &self.clipboard {
            Some(Copied::Layers(l)) if !l.is_empty() => Some(l),
            _ => None,
        }
    }

    /// The row menu's Copy on row `index`: it and, when it is the selected one, every row selected
    /// beside it (a group with what is in it), for Paste. No undo step.
    pub fn copy_rows(&mut self, index: usize) -> bool {
        self.end_stroke();
        self.drop_lift();
        let mut tops = self.acting_tops(LayerList::Rows, index);
        // the camera is never copied (a scene has one)
        if let Some(c) = self.clip() {
            tops.retain(|&k| !c.layers.get(k).is_some_and(|r| r.is_camera()));
        }
        let rows = self.clip().map(|c| blocks_of(&c.layers, &tops)).unwrap_or_default();
        if rows.is_empty() {
            return false;
        }
        let links = self.row_links(&rows);
        self.put_on_clipboard(Copied::Rows(rows));
        self.keep_row_links(links);
        self.changed();
        true
    }

    /// Keeps `links` (see [`Editor::row_links`]) with the rows just copied, and each parent's file
    /// name here with them: pasted into another project, a row there with a parent's id is another
    /// row (see [`Editor::paste_rows`]).
    pub(super) fn keep_row_links(&mut self, links: Vec<(Id, Id)>) {
        let parents = names_of(&self.project.file, links.iter().map(|(_, parent)| *parent));
        self.clipboard_names.extend(parents);
        self.clipboard_links = links;
    }

    /// The keyboard's Copy Animation Layer: the selected rows.
    pub fn copy_chosen_rows(&mut self) -> bool {
        self.copy_rows(self.layer)
    }

    /// The Layers panel's Copy on layer `index` of the current drawing: it and, when it is the
    /// selected one, every layer of the drawing selected beside it (a group with what is in it),
    /// for Paste; a layer's own transparency lock isn't copied. No undo step.
    pub fn copy_layers(&mut self, index: usize) -> bool {
        self.end_stroke();
        self.drop_lift();
        let tops = self.acting_tops(LayerList::DrawingLayers, index);
        let mut layers = self.current_drawing().map(|d| blocks_of(&d.layers, &tops)).unwrap_or_default();
        if layers.is_empty() {
            return false;
        }
        for l in &mut layers {
            l.alpha_lock = false;
        }
        self.put_on_clipboard(Copied::Layers(layers));
        self.changed();
        true
    }

    /// The keyboard's Copy: the selected rows when the selected row is a group of rows; two layers
    /// or more when they are selected; else what is selected on the selected layer (all of it
    /// without a selection).
    pub fn keyboard_copy(&mut self) -> bool {
        if self.clip().and_then(|c| c.layers.get(self.layer)).is_some_and(AnimationLayer::is_group) {
            return self.copy_chosen_rows();
        }
        if self.chosen(LayerList::DrawingLayers).len() >= 2 {
            return self.copy_layers(self.selected_drawing_layer());
        }
        self.copy_selection(false)
    }

    /// The drawing menu's Copy: every selected drawing (the current one and those beside it), with
    /// its row's place, for Paste. No undo step. Nothing is copied (what was copied stays) when one
    /// of them isn't on a plain row.
    pub fn copy_drawings(&mut self) -> bool {
        self.end_stroke();
        self.drop_lift();
        let chosen = self.chosen_drawings();
        let Some(clip) = self.clip() else { return false };
        let mut found: Vec<(usize, &Drawing)> = Vec::with_capacity(chosen.len());
        for id in &chosen {
            let Some((k, row)) = clip.layers.iter().enumerate().find(|(_, r)| r.drawing_index(*id).is_some()) else {
                continue;
            };
            if row.is_group() {
                return false;
            }
            if let Some(d) = row.drawings.iter().find(|d| d.id == *id) {
                found.push((k, d));
            }
        }
        if found.is_empty() {
            return false;
        }
        // the rows top first, each taking its place among them
        let mut places: Vec<usize> = found.iter().map(|(k, _)| *k).collect();
        places.sort_unstable();
        places.dedup();
        let mut drawings: Vec<(usize, Drawing)> =
            found.into_iter().map(|(k, d)| (places.iter().position(|p| *p == k).unwrap_or(0), d.clone())).collect();
        drawings.sort_by_key(|(_, d)| d.start);
        self.put_on_clipboard(Copied::Drawings { rows: places.len(), drawings });
        self.changed();
        true
    }

    /// The selected row takes drawings and layers pasted: a plain row (not a group), unlocked.
    fn row_takes_paste(&self) -> bool {
        self.clip().and_then(|c| c.layers.get(self.layer)).is_some_and(|r| r.holds_drawings() && !r.locked)
    }

    /// Paste would put copied drawings in.
    pub fn can_paste_drawings(&self) -> bool {
        matches!(&self.clipboard, Some(Copied::Drawings { drawings, .. }) if !drawings.is_empty())
            && self.row_takes_paste()
    }

    /// Paste would add the copied layers.
    pub fn can_paste_layers(&self) -> bool {
        self.copied_layers().is_some() && self.row_takes_paste()
    }

    /// Paste would add the copied rows: any row selected, whatever it is (the paper's too).
    pub fn can_paste_rows(&self) -> bool {
        matches!(&self.clipboard, Some(Copied::Rows(rows)) if !rows.is_empty())
            && self.clip().is_some_and(|c| self.layer <= c.layers.len())
    }

    /// Paste would do something with what was copied.
    pub fn can_paste(&self) -> bool {
        self.system_picture_first() || self.can_paste_drawings() || self.can_paste_layers() || self.can_paste_rows()
    }

    /// The system's clipboard holds a picture another app copied, `stamp` telling one copy from the
    /// next (none: no picture there). A copy not seen before is newer than what was copied here.
    pub fn note_system_picture(&mut self, stamp: Option<u64>) {
        match stamp {
            None => self.system_picture = None,
            Some(s) if self.system_picture.map(|p| p.0) != Some(s) => self.system_picture = Some((s, true)),
            Some(_) => {}
        }
    }

    /// Paste takes the picture on the system's clipboard: it was copied after anything here, and
    /// the selected row takes layers.
    pub fn system_picture_first(&self) -> bool {
        self.system_picture.is_some_and(|p| p.1) && self.row_takes_paste()
    }

    /// A Paste asked for the system's picture since last asked: the interface reads it and hands it
    /// to [`Editor::paste_picture`].
    pub fn take_system_paste(&mut self) -> bool {
        std::mem::take(&mut self.system_paste_wanted)
    }

    /// A Paste asked for the system's picture and the interface hasn't taken it yet (a Paste that
    /// put nothing in itself still pastes, once the picture is read in).
    pub(crate) fn system_paste_waiting(&self) -> bool {
        self.system_paste_wanted
    }

    /// A picture from the system's clipboard as a new pixel layer right above the selected one
    /// (on an empty frame, in a new drawing made there), centred and shrunk to fit the canvas,
    /// selected, with the transform tool picked. One undo step.
    pub(crate) fn paste_picture(&mut self, picture: &crate::library_import::Picture) -> bool {
        let canvas = self.canvas_size();
        let Some(pixels) = super::video::placed_picture(picture, canvas) else { return false };
        if !self.row_takes_paste() {
            return false;
        }
        let done = self.step(Step::LayersPasted, |e| {
            if e.current_drawing_index().is_none() {
                let (k, frame) = (e.layer, e.frame);
                let drawing = e.project.new_drawing(frame, e.drawing_length.max(1));
                if !e.add_on_row(k, drawing) {
                    return false;
                }
                e.frame = frame;
                e.drawing_layer = 0;
                // the new drawing's own empty layer takes the picture
                let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.first_mut()) else { return false };
                PASTED_PICTURE.clone_into(&mut l.name);
                l.pixels = pixels;
                return e.clear_secondary_in_step();
            }
            let Some(d) = e.current_drawing() else { return false };
            let at = e.selected_drawing_layer().min(d.layers.len());
            let depth = d.layers.get(at).map_or(0, |l| l.depth);
            let name = Project::free_name(PASTED_PICTURE, d.layers.iter().map(|l| l.name.as_str()));
            let mut l = e.project.new_drawing_layer(&name);
            l.pixels = pixels;
            l.depth = depth;
            let Some(d) = e.current_drawing_mut() else { return false };
            d.layers.insert(at, l);
            d.settle_groups();
            e.drawing_layer = at;
            e.clear_secondary_in_step()
        });
        if done {
            self.pick_tool(Tool::Pointer);
        }
        done
    }

    /// The keyboard's Paste: keys into the selected property rows on their own frames, rows above the
    /// selected one, drawings along the rows, or layers as new layers.
    pub fn paste(&mut self) -> bool {
        // library items: onto the stage, each on a row of its own
        if self.can_paste_library() && !self.system_picture_first() {
            return self.library_paste_on_stage();
        }
        // a picture copied in another app since: the interface reads it in
        if self.system_picture_first() {
            self.system_paste_wanted = true;
            return false;
        }
        // copied keys: into the selected property rows, on their own frames
        if matches!(self.clipboard, Some(Copied::Keys(_))) {
            return self.paste_keys(None);
        }
        if self.can_paste_rows() {
            self.paste_rows(false)
        } else if self.can_paste_drawings() {
            self.paste_drawings()
        } else {
            self.paste_layers()
        }
    }

    /// The drawing menu's Paste: as the keyboard's, a pasted group of rows moved to start on the
    /// current frame.
    pub fn paste_from_menu(&mut self) -> bool {
        if self.can_paste_rows() && !self.system_picture_first() { self.paste_rows(true) } else { self.paste() }
    }

    /// The Layers panel's list, empty (an empty frame), offers Paste for copied layers (or a
    /// picture copied in another app).
    pub fn layers_paste_offered(&self) -> bool {
        self.current_drawing().is_none() && (self.can_paste_layers() || self.system_picture_first())
    }

    /// Adds the copied layers to the current drawing right above the selected layer, beside it (on
    /// an empty frame, into a new drawing made there as Add Drawing makes one), selects the top one
    /// and picks the transform tool. One undo step.
    pub fn paste_layers(&mut self) -> bool {
        if self.system_picture_first() {
            self.system_paste_wanted = true;
            return false;
        }
        let Some(layers) = self.copied_layers().map(<[_]>::to_vec).filter(|_| self.can_paste_layers()) else {
            return false;
        };
        let (w, h) = self.canvas_size();
        let names = self.clipboard_names.clone();
        let mut pasted = None;
        let done = self.step(Step::LayersPasted, |e| {
            if e.current_drawing_index().is_none() {
                let (k, frame) = (e.layer, e.frame);
                let drawing = e.project.new_drawing(frame, e.drawing_length.max(1));
                if !e.add_on_row(k, drawing) {
                    return false;
                }
                e.frame = frame;
                e.drawing_layer = 0;
            }
            let Some(d) = e.current_drawing() else { return false };
            let at = e.selected_drawing_layer().min(d.layers.len());
            let depth = d.layers.get(at).map_or(0, |l| l.depth);
            let taken = e.take_in_stash();
            let mut copies = copy_layers_named(&mut e.project, &layers, &names);
            for l in &mut copies {
                l.depth += depth;
                l.fill_reference = false;
                // copied from a canvas of another size: where it was, on this one
                l.fit_canvas(w, h);
                relink(l, taken.as_ref(), &e.project);
            }
            pasted = copies.first().map(|l| l.id);
            let Some(d) = e.current_drawing_mut() else { return false };
            d.layers.splice(at..at, copies);
            e.drawing_layer = at;
            e.clear_secondary_in_step()
        });
        if done {
            // with Settings' merge after pasting, one layer merges down once it has been placed
            let one = matches!(layers.as_slice(), [l] if !l.is_group());
            self.merge_pasted = pasted.filter(|_| self.merge_after_paste && one);
            self.pick_tool(Tool::Pointer);
        }
        done
    }

    /// Settings' Merge Down Pixel and Vector Layers After Pasting.
    pub fn set_merge_after_paste(&mut self, on: bool) {
        self.merge_after_paste = on;
        if !on {
            self.merge_pasted = None;
        }
    }

    /// The transform tool put away: the one layer pasted with merge after pasting on merges into
    /// the layer under it, when it is still in the current drawing and can. Its own undo step.
    pub(super) fn merge_pasted_down(&mut self) -> bool {
        let Some(id) = self.merge_pasted.take() else { return false };
        let at = self.current_drawing().and_then(|d| d.layers.iter().position(|l| l.id == id));
        at.is_some_and(|i| self.can_merge_down(i) && self.merge_down(i))
    }

    /// Adds the copied rows right above the selected row, beside it, their drawings on the frames
    /// they were on; with `retime`, a copied group of rows is moved to start on the current frame.
    /// The lowest copied row is selected. In the transform hierarchy, a copy follows the copy of
    /// the row its original followed when both were copied together (a group with what is in it),
    /// else that row itself when the scene has it (the row of the project it was copied in: one
    /// with the same id in another project is no parent of it). One undo step.
    pub fn paste_rows(&mut self, retime: bool) -> bool {
        let Some(Copied::Rows(rows)) = self.clipboard.clone().filter(|_| self.can_paste_rows()) else { return false };
        let links = self.clipboard_links.clone();
        let names = self.clipboard_names.clone();
        let (w, h) = self.canvas_size();
        self.step(Step::RowsPasted, |e| {
            let (at, frame) = (e.layer, e.frame);
            let Some(clip) = e.clip() else { return false };
            // above the selected row, or the paper's (at the top level)
            let Some(depth) = clip.layers.get(at).map(|r| r.depth).or((at == clip.layers.len()).then_some(0)) else {
                return false;
            };
            let scene_end = clip.length();
            let taken = e.take_in_stash();
            let mut copies = copy_rows_named(&mut e.project, &rows, &names);
            // each copied row's record (a copied top with what is in it), and its copy
            let records: Vec<usize> = rows
                .iter()
                .scan(0usize, |n, r| {
                    if r.depth == 0 {
                        *n += 1;
                    }
                    Some(*n)
                })
                .collect();
            let pairs: Vec<(Id, Id)> = rows.iter().zip(&copies).map(|(o, c)| (o.id, c.id)).collect();
            for r in &mut copies {
                r.fill_reference = false;
                relink_row(r, taken.as_ref(), &e.project);
                for l in r.drawings.iter_mut().flat_map(|d| d.layers.iter_mut()) {
                    l.fill_reference = false;
                    l.fit_canvas(w, h);
                }
            }
            let tops: Vec<usize> = (0..copies.len()).filter(|&k| copies.get(k).is_some_and(|r| r.depth == 0)).collect();
            if retime {
                for &k in &tops {
                    let end = block_end(&copies, k);
                    if let Some(block) = copies.get_mut(k..end) {
                        retime_group(block, frame, scene_end);
                    }
                }
            }
            for r in &mut copies {
                r.depth += depth;
            }
            let Some(&lowest) = tops.last() else { return false };
            // the parents that are still themselves here: named in this project as where they
            // were copied (another project numbers its own rows with the same ids)
            let known: Vec<Id> = links
                .iter()
                .map(|(_, parent)| *parent)
                .filter(|p| names.get(p).is_some_and(|n| *n == e.project.file.uuid(Kind::Object, *p)))
                .collect();
            let Some(clip) = e.clip_mut() else { return false };
            clip.layers.splice(at..at, copies);
            let record_of = |id: Id| pairs.iter().position(|(o, _)| *o == id).and_then(|k| records.get(k)).copied();
            clip.link_copies(
                &pairs,
                |o| {
                    let parent = links.iter().find(|(c, _)| *c == o).map(|(_, p)| *p)?;
                    let together = record_of(o).is_some() && record_of(o) == record_of(parent);
                    (together || known.contains(&parent)).then_some(parent)
                },
                |o, parent| {
                    let together = record_of(o).is_some() && record_of(o) == record_of(parent);
                    together.then(|| pairs.iter().find(|(s, _)| *s == parent).map(|(_, c)| *c)).flatten()
                },
            );
            e.layer = at + lowest;
            e.drawing_layer = 0;
            e.clear_secondary_in_step()
        })
    }

    /// Copies of `drawings` with new ids, each `shift` frames later, their pictures the canvas's
    /// size, linked as [`relink`] links (`taken`: the stash's part taken in); `names`: the
    /// drawings' layers' file names in the project they were copied in (pasted, the clipboard's).
    fn pasted_copies(
        &mut self,
        drawings: &[&Drawing],
        shift: i64,
        taken: Option<&HashMap<Id, Id>>,
        names: Option<&HashMap<Id, String>>,
    ) -> Vec<Drawing> {
        let (w, h) = self.canvas_size();
        drawings
            .iter()
            .map(|d| {
                let mut copy = self.project.copy_drawing(d);
                copy.start = (i64::from(d.start) + shift).clamp(1, i64::from(u32::MAX)) as u32;
                // bones bound to the copied layers by their names where they were copied
                if let Some(names) = names {
                    let renamed: HashMap<String, String> = d
                        .layers
                        .iter()
                        .zip(&copy.layers)
                        .filter_map(|(o, c)| {
                            Some((names.get(&o.id)?.clone(), self.project.file.uuid(Kind::Object, c.id)))
                        })
                        .collect();
                    for l in &mut copy.layers {
                        rename_bindings(&mut l.effects, &renamed);
                    }
                }
                for l in &mut copy.layers {
                    l.fit_canvas(w, h);
                    relink(l, taken, &self.project);
                }
                copy
            })
            .collect()
    }

    /// Pastes the copied drawings after the current drawing (on the current frame when the selected
    /// row has none there), along the selected row and those shown under it; the current frame goes
    /// to the paste's first frame. One undo step.
    pub fn paste_drawings(&mut self) -> bool {
        if !self.can_paste_drawings() {
            return false;
        }
        let Some(Copied::Drawings { rows, drawings }) = self.clipboard.clone() else { return false };
        let Some((first, span)) = span_of(drawings.iter().map(|(_, d)| d)) else { return false };
        let names = self.clipboard_names.clone();
        self.step(Step::DrawingsPasted, |e| {
            let at = e.current_drawing().map_or(e.frame, |d| d.end().saturating_add(1));
            let Some(clip) = e.clip() else { return false };
            // copied row k goes to the row k places under the selected one as the timeline shows them
            let shown = tooncraft_engine::groups::shown(&clip.layers);
            let base = shown.iter().position(|&i| i == e.layer);
            let targets: Vec<Option<usize>> = (0..rows)
                .map(|k| {
                    let place = if k == 0 { Some(e.layer) } else { base.and_then(|b| shown.get(b + k)).copied() };
                    place.filter(|&i| clip.layers.get(i).is_some_and(|r| r.holds_drawings() && !r.locked))
                })
                .collect();
            let shift = i64::from(at) - i64::from(first);
            // what was put by with them comes in once, when something is pasted
            let lands = targets.iter().enumerate().any(|(k, t)| t.is_some() && drawings.iter().any(|(r, _)| *r == k));
            if !lands {
                return false;
            }
            let taken = e.take_in_stash();
            let mut done = false;
            for (k, target) in targets.into_iter().enumerate() {
                let Some(row) = target else { continue };
                let mine: Vec<&Drawing> = drawings.iter().filter(|(r, _)| *r == k).map(|(_, d)| d).collect();
                if mine.is_empty() {
                    continue;
                }
                let copies = e.pasted_copies(&mine, shift, taken.as_ref(), Some(&names));
                let scene = e.scene;
                if let Some(r) = super::open_clip(&mut e.project, scene, e.entered.last().map(|x| x.clip))
                    .and_then(|c| c.layers.get_mut(row))
                {
                    r.paste_drawings(at, span, copies);
                    done = true;
                }
            }
            if done {
                e.frame = at;
            }
            done && e.clear_secondary_in_step()
        })
    }

    /// Duplicate with two drawings or more selected: each row's selected drawings pasted again right
    /// after the last of them, as Paste places drawings (the clipboard left as it was). A locked row
    /// asks to be unlocked and nothing is done. The current frame goes to the selected row's first
    /// copy (it stays when that row has none). One undo step.
    pub(super) fn duplicate_chosen_drawings(&mut self) -> bool {
        let chosen = self.chosen_drawings();
        let Some(clip) = self.clip() else { return false };
        let mut rows: Vec<usize> = Vec::new();
        for id in &chosen {
            let Some(k) = clip.layers.iter().position(|r| r.drawing_index(*id).is_some()) else { return false };
            if !rows.contains(&k) {
                rows.push(k);
            }
        }
        if let Some(locked) = rows.iter().filter_map(|&k| clip.layers.get(k)).find(|r| r.locked) {
            let id: Id = locked.id;
            self.locked_prompt = Some(LockedGroup { list: LayerList::Rows, id, why: Refused::RowLocked });
            self.changed();
            return false;
        }
        self.step(Step::DrawingDuplicated, |e| {
            let primary = e.layer;
            let mut frame = None;
            let mut done = false;
            for k in rows {
                let Some(row) = e.clip().and_then(|c| c.layers.get(k)) else { continue };
                let mine: Vec<Drawing> = row.drawings.iter().filter(|d| chosen.contains(&d.id)).cloned().collect();
                let Some((first, span)) = span_of(mine.iter()) else { continue };
                let at = first.saturating_add(span);
                let refs: Vec<&Drawing> = mine.iter().collect();
                let copies = e.pasted_copies(&refs, i64::from(span), None, None);
                let scene = e.scene;
                if let Some(r) = super::open_clip(&mut e.project, scene, e.entered.last().map(|x| x.clip))
                    .and_then(|c| c.layers.get_mut(k))
                {
                    r.paste_drawings(at, span, copies);
                    done = true;
                }
                if k == primary {
                    frame = Some(at);
                }
            }
            if let Some(f) = frame {
                e.frame = f;
            }
            done && e.clear_secondary_in_step()
        })
    }
}

#[cfg(test)]
mod tests {
    use tooncraft_engine::geom::Vec2;
    use tooncraft_engine::project::Project;
    use tooncraft_engine::projfile::EditState;

    use tooncraft_engine::groups::Group;

    use super::*;
    use crate::chrome;
    use crate::editor::{DrawingMenuAt, GridWindow, SelectionAction, Tool};
    use crate::{DrawingAction as A, Shortcut};

    const FW: f32 = 80.0;
    const WIN: GridWindow = GridWindow { left: 0.0, width: 800.0, height: 300.0 };

    /// Rows R1 (top), R2, … of `spans` each, every drawing painted with one pixel at (its start, 0)
    /// so copies can be told apart; R1 selected on frame 1.
    fn editor(spans: &[&[(u32, u32)]]) -> Editor {
        let mut p = Project::new("t", 16, 16, 24);
        let mut rows = Vec::new();
        for (k, row_spans) in spans.iter().enumerate() {
            let mut row = p.new_animation_layer(&format!("R{}", k + 1));
            row.drawings = row_spans
                .iter()
                .map(|&(s, n)| {
                    let mut d = p.new_drawing(s, n);
                    d.layers[0].pixels.paste(s as i32, 0, 1, 1, &[0, 0, 0, 255]);
                    d
                })
                .collect();
            rows.push(row);
        }
        if let Some(c) = p.scenes.first_mut() {
            c.layers = rows;
        }
        Editor::new(p)
    }

    fn spans(e: &Editor) -> Vec<Vec<(u32, u32)>> {
        e.clip().unwrap().layers.iter().map(|r| r.drawings.iter().map(|d| (d.start, d.length)).collect()).collect()
    }

    /// Where each drawing was painted (the start of the drawing it is a copy of), row by row.
    fn painted(e: &Editor) -> Vec<Vec<u32>> {
        let first_ink = |d: &Drawing| (0..16).find(|&x| d.layers[0].pixels.pixel(x, 0)[3] > 0).unwrap_or(99);
        e.clip().unwrap().layers.iter().map(|r| r.drawings.iter().map(first_ink).collect()).collect()
    }

    fn at(r: usize, f: u32) -> Vec2 {
        Vec2::new(chrome::frame_x(f, FW, 0.0) + 10.0, r as f32 * chrome::TIMELINE_ROW + 10.0)
    }

    fn tap(e: &mut Editor, p: Vec2, now: f64) -> Option<DrawingMenuAt> {
        e.grid_press(p, FW, WIN, now);
        e.grid_release(now + 0.05)
    }

    #[test]
    fn copied_drawings_paste_after_the_current_drawing_pushing_what_follows() {
        // R1 A[1-2] B[3] C[4]; R2 X[1-2], copied by the drawing menu
        let mut e = editor(&[&[(1, 2), (3, 1), (4, 1)], &[(1, 2)]]);
        e.select_layer(1);
        assert!(tap(&mut e, at(1, 1), 0.0).is_some());
        assert!(e.drawing_action(A::Copy));
        // on A's second frame: still after A, B and C two along, the frame on the copy
        e.select_layer(0);
        e.go_to_frame(2);
        assert!(e.can_paste_drawings());
        assert!(e.paste());
        assert_eq!(spans(&e)[0], vec![(1, 2), (3, 2), (5, 1), (6, 1)]);
        assert_eq!(painted(&e)[0], vec![1, 1, 3, 4]);
        assert_eq!(e.frame(), 3);
        // on an empty frame: there
        e.go_to_frame(8);
        assert!(e.paste());
        assert_eq!(spans(&e)[0].last(), Some(&(8, 2)));
        // every paste a copy of its own
        let mut ids: Vec<Id> = e.clip().unwrap().layers[0].drawings.iter().map(|d| d.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 5);
        // each paste one undo step, the clipboard kept
        assert!(e.undo());
        assert!(e.undo());
        assert_eq!(spans(&e)[0], vec![(1, 2), (3, 1), (4, 1)]);
        assert!(e.can_paste_drawings());
    }

    #[test]
    fn drawings_of_several_rows_paste_down_the_rows_from_the_selected_one() {
        // R1 A[2] and R3 W[3-4] copied (R2 in between not)
        let mut e = editor(&[&[(2, 1)], &[(1, 2), (3, 1)], &[(3, 2)]]);
        e.go_to_frame(2);
        e.secondary_drawings = vec![e.clip().unwrap().layers[2].drawings[0].id];
        assert!(e.copy_drawings());
        // pasted from R2's first drawing: into R2 and the row right under it, from frame 3 for 3
        // frames; R2's Z and R3's W (frame 3 in the paste) move on whole
        e.select_layer(1);
        e.go_to_frame(1);
        assert!(e.paste());
        assert_eq!(spans(&e)[1], vec![(1, 2), (3, 1), (6, 1)]);
        assert_eq!(painted(&e)[1], vec![1, 2, 3]);
        assert_eq!(spans(&e)[2], vec![(4, 2), (6, 2)]);
        assert_eq!(painted(&e)[2], vec![3, 3]);
        assert_eq!(e.frame(), 3);
        // from the bottom row the second copied row has nowhere to go; a locked row takes none
        assert!(e.undo());
        e.select_layer(2);
        assert!(e.paste());
        assert_eq!(spans(&e)[2], vec![(1, 1), (4, 2)]);
        assert!(e.undo());
        e.set_layer_locked(2, true);
        e.select_layer(1);
        assert!(e.paste());
        assert_eq!(spans(&e)[2], vec![(3, 2)]);
    }

    #[test]
    fn paste_needs_an_unlocked_plain_row_and_one_kind_is_copied_at_a_time() {
        let mut e = editor(&[&[(1, 1)], &[(1, 1)]]);
        assert!(e.copy_drawings());
        e.set_layer_locked(1, true);
        e.select_layer(1);
        assert!(!e.can_paste() && !e.paste());
        assert!(tap(&mut e, at(1, 1), 0.0).is_some());
        assert!(!e.drawing_menu().iter().flatten().any(|a| *a == A::Paste));
        // hidden is fine
        e.set_layer_locked(1, false);
        e.set_layer_visible(1, false);
        assert!(e.can_paste_drawings());
        // the layer's Copy drops the drawings, and the drawings' Copy the layer
        e.select_layer(0);
        assert!(e.copy_selection(false));
        assert!(!e.can_paste_drawings() && e.can_paste_layers());
        assert!(e.selection_actions().contains(&SelectionAction::Paste));
        assert!(e.copy_drawings());
        assert!(e.can_paste_drawings() && !e.can_paste_layers());
        assert!(!e.selection_actions().contains(&SelectionAction::Paste));
    }

    #[test]
    fn the_empty_frames_menu_opens_on_a_second_tap_and_adds_or_duplicates_there() {
        let mut e = editor(&[&[(1, 2)], &[(1, 1)]]);
        // the first tap moves there, the second opens the menu at the cell's middle
        assert!(tap(&mut e, at(0, 4), 0.0).is_none());
        assert_eq!(e.frame(), 4);
        assert_eq!(
            tap(&mut e, at(0, 4), 1.0),
            Some(DrawingMenuAt { frame: 4, y: chrome::TIMELINE_ROW / 2.0, cell_menu: None, key_menu: false })
        );
        assert_eq!(e.drawing_menu(), vec![vec![A::SelectMultiple], vec![A::AddDrawing, A::Duplicate]]);
        // with drawings copied, Paste comes first, and pastes on the empty frame
        e.select_layer(1);
        e.go_to_frame(1);
        assert!(e.copy_drawings());
        e.select_layer(0);
        e.go_to_frame(4);
        assert!(tap(&mut e, at(0, 4), 2.0).is_some());
        assert_eq!(e.drawing_menu()[0], vec![A::Paste, A::SelectMultiple]);
        assert!(e.drawing_action(A::Paste));
        assert_eq!(spans(&e)[0], vec![(1, 2), (4, 1)]);
        assert!(e.undo());
        // Duplicate Drawing: a copy of the drawing before it there, the magnet stretching that one
        assert!(tap(&mut e, at(0, 4), 3.0).is_some());
        assert!(e.drawing_action(A::Duplicate));
        assert_eq!(spans(&e)[0], vec![(1, 3), (4, 2)]);
        assert_eq!(painted(&e)[0], vec![1, 1]);
        assert_eq!(e.frame(), 4);
        assert!(e.undo());
        assert!(tap(&mut e, at(0, 4), 4.0).is_some());
        assert!(e.drawing_action(A::AddDrawing));
        assert_eq!(spans(&e)[0], vec![(1, 3), (4, 1)]);
        assert_eq!(e.frame(), 4);
        // a tap on a drawing that changes nothing isn't the empty frame's
        assert!(tap(&mut e, at(1, 1), 5.0).is_none());
        assert!(tap(&mut e, at(1, 1), 6.0).is_some());
        assert!(e.drawing_menu()[0].contains(&A::Copy));
    }

    #[test]
    fn the_drawing_menus_add_drawing_acts_on_the_selected_row_and_keeps_the_frame() {
        let mut e = editor(&[&[(2, 4), (6, 1)], &[(2, 4)]]);
        e.set_split_drawings(false);
        e.go_to_frame(3);
        e.secondary_rows = vec![e.clip().unwrap().layers[1].id];
        assert!(tap(&mut e, at(0, 3), 0.0).is_some());
        assert!(e.drawing_action(A::AddDrawing));
        assert_eq!(spans(&e), vec![vec![(2, 4), (6, 1), (7, 1)], vec![(2, 4)]]);
        assert_eq!(e.frame(), 3);
    }

    #[test]
    fn duplicating_several_pastes_each_rows_drawings_after_themselves() {
        // R1 A[1] X[2] B[3] D[4]; R2 C[1-2] E[3]; A, B and C selected
        let mut e = editor(&[&[(1, 1), (2, 1), (3, 1), (4, 1)], &[(1, 2), (3, 1)]]);
        let layers = &e.clip().unwrap().layers;
        let (b, c) = (layers[0].drawings[2].id, layers[1].drawings[0].id);
        e.secondary_drawings = vec![b, c];
        // something copied before stays copied
        assert!(e.copy_selection(false));
        assert!(e.duplicate_drawing());
        // R1: A and B again after B, X's frame left empty between them, D pushed on; R2: C after itself
        assert_eq!(spans(&e)[0], vec![(1, 1), (2, 1), (3, 1), (4, 1), (6, 1), (7, 1)]);
        assert_eq!(painted(&e)[0], vec![1, 2, 3, 1, 3, 4]);
        assert_eq!(spans(&e)[1], vec![(1, 2), (3, 2), (5, 1)]);
        assert_eq!(e.frame(), 4);
        assert_eq!(e.chosen_drawings().len(), 1);
        assert!(e.can_paste_layers());
        assert!(e.undo());
        assert_eq!(spans(&e)[0].len(), 4);
        // a locked row asks first and nothing is done
        e.set_layer_locked(1, true);
        e.secondary_drawings = vec![c];
        assert!(!e.duplicate_drawing());
        assert_eq!(e.locked_prompt().map(|(n, _, why)| (n, why)), Some(("R2".to_owned(), Refused::RowLocked)));
        assert_eq!(spans(&e)[1].len(), 2);
    }

    #[test]
    fn drawings_copied_in_another_project_paste_there_with_their_paint_where_it_was() {
        let mut e = editor(&[&[(1, 1)]]);
        assert!(e.copy_drawings());
        let mut p = Project::new("wide", 32, 8, 24);
        let mut row = p.new_animation_layer("Other");
        row.drawings.clear();
        if let Some(c) = p.scenes.first_mut() {
            c.layers = vec![row];
        }
        e.open(p, &EditState::default());
        assert!(crate::keys::run(&mut e, Shortcut::Paste, 0.0));
        let d = &e.clip().unwrap().layers[0].drawings[0];
        assert_eq!((d.start, d.layers[0].pixels.width(), d.layers[0].pixels.height()), (1, 32, 8));
        assert_eq!(d.layers[0].pixels.pixel(1, 0)[3], 255);
    }

    #[test]
    fn sound_and_video_rows_copied_into_another_project_bring_their_sound_and_video() {
        use tooncraft_engine::audio::{Sound, SoundType};
        let mut p = Project::new("source", 16, 16, 24);
        let beat = p.new_id();
        p.sounds.push(Sound::new(beat, "Beat", SoundType::Wav, vec![0; 8]));
        let film = p.add_video("Film", std::sync::Arc::new(vec![1, 2, 3]), (8, 6), 12.0, 1.0).unwrap();
        let sound_row = p.new_sound_row("Beat", beat, 1, 4);
        let video_row = p.new_video_row(film, (16, 16));
        if let Some(c) = p.scenes.first_mut() {
            c.layers.splice(0..0, [sound_row, video_row]);
        }
        let mut e = Editor::new(p);
        e.secondary_rows = vec![e.clip().unwrap().layers[1].id];
        assert!(e.copy_rows(0));
        // into another project (whose own ids may be the same numbers)
        let mut other = Project::new("other", 16, 16, 24);
        let own = other.new_id();
        other.sounds.push(Sound::new(own, "Own", SoundType::Wav, vec![0; 4]));
        e.open(other, &EditState::default());
        assert!(e.paste_rows(false));
        let rows = &e.clip().unwrap().layers;
        let new_beat = e.project.sounds.iter().find(|s| s.name == "Beat").map(|s| s.id).unwrap();
        let new_film = e.project.videos.iter().find(|v| v.name == "Film").map(|v| v.id).unwrap();
        let played: Vec<Id> = rows
            .iter()
            .flat_map(|r| &r.drawings)
            .flat_map(|d| &d.layers)
            .filter_map(|l| l.audio.as_ref())
            .map(|a| a.sound)
            .collect();
        assert_eq!(played, vec![new_beat]);
        assert_eq!(rows.iter().filter_map(|r| r.video).collect::<Vec<_>>(), vec![new_film]);
        assert_eq!(e.project.sounds.len(), 2);
        // one undo step takes the rows, the sound and the video away together
        assert!(e.undo());
        assert_eq!((e.project.sounds.len(), e.project.videos.len()), (1, 0));
        // rows needing nothing paste as they are
        assert!(e.copy_rows(0));
        assert!(e.paste_rows(false));
        assert_eq!((e.project.sounds.len(), e.project.videos.len()), (1, 0));
    }

    fn names(e: &Editor) -> Vec<String> {
        e.clip().unwrap().layers.iter().map(|r| r.name.clone()).collect()
    }

    fn depths(e: &Editor) -> Vec<usize> {
        e.clip().unwrap().layers.iter().map(|r| r.depth).collect()
    }

    /// Makes row `g` a group of rows holding the `n` rows under it.
    fn group_rows(e: &mut Editor, g: usize, n: usize, group: Group) {
        let clip = e.clip_mut().unwrap();
        clip.layers[g].group = Some(group);
        clip.layers[g].drawings.clear();
        for r in &mut clip.layers[g + 1..=g + n] {
            r.depth += 1;
        }
        clip.settle_groups();
    }

    #[test]
    fn copied_rows_paste_above_the_selected_row_as_they_were() {
        // R1 A[1-2] (the scene's fill reference), R2 B[3], R3 C[2] (hidden); R1 and R3 copied
        let mut e = editor(&[&[(1, 2)], &[(3, 1)], &[(2, 1)]]);
        assert!(e.toggle_row_fill_reference(0));
        assert!(e.set_layer_visible(2, false));
        e.secondary_rows = vec![e.clip().unwrap().layers[2].id];
        let steps = e.can_undo();
        assert!(e.copy_rows(0));
        assert_eq!(e.can_undo(), steps);
        assert!(e.can_paste_rows() && !e.can_paste_drawings() && !e.can_paste_layers());
        // pasted above R2 (locked: no matter), in their order, on their own frames, named as they were
        assert!(e.set_layer_locked(1, true));
        e.select_layer(1);
        e.go_to_frame(5);
        assert!(e.paste_rows(false));
        assert_eq!(names(&e), ["R1", "R1", "R3", "R2", "R3"]);
        assert_eq!(spans(&e), vec![vec![(1, 2)], vec![(1, 2)], vec![(2, 1)], vec![(3, 1)], vec![(2, 1)]]);
        assert_eq!(painted(&e), vec![vec![1], vec![1], vec![2], vec![3], vec![2]]);
        let rows = &e.clip().unwrap().layers;
        assert!(rows[0].fill_reference && !rows[1].fill_reference);
        assert!(!rows[2].visible && rows[3].locked);
        assert!(rows[1].id != rows[0].id && rows[1].drawings[0].id != rows[0].drawings[0].id);
        // the lowest copy selected, the frame kept; again: copies of their own
        assert_eq!((e.layer, e.frame()), (2, 5));
        assert!(e.paste_rows(false));
        assert_eq!(names(&e).len(), 7);
        // one undo step each
        assert!(e.undo());
        assert!(e.undo());
        assert_eq!(names(&e), ["R1", "R2", "R3"]);
    }

    #[test]
    fn a_copied_group_of_rows_pastes_once_and_the_drawing_menu_moves_it_to_the_frame() {
        // G[5-10] (R1 made a group) holding R2 (a drawing at 5); R3 A[1]
        let mut e = editor(&[&[], &[(5, 1)], &[(1, 1)]]);
        group_rows(&mut e, 0, 1, Group { start: Some(5), end: Some(10), ..Group::default() });
        // the group and its row both selected: the row is copied once, in the group
        e.select_layer(0);
        e.secondary_rows = vec![e.clip().unwrap().layers[1].id];
        assert!(e.copy_rows(0));
        // the row menu's Paste Above on R3: where it was in time
        e.select_layer(2);
        e.go_to_frame(20);
        assert!(e.paste_rows(false));
        assert_eq!(names(&e), ["R1", "R2", "R1", "R2", "R3"]);
        assert_eq!(spans(&e)[3], vec![(5, 1)]);
        assert!(e.undo());
        // the drawing menu's Paste: the group starts on the frame, its length and drawings along
        e.select_layer(2);
        e.go_to_frame(20);
        assert!(e.paste_from_menu());
        let rows = &e.clip().unwrap().layers;
        assert_eq!(rows[2].group.map(|g| (g.start, g.end)), Some((Some(20), Some(25))));
        assert_eq!(spans(&e)[3], vec![(20, 1)]);
        assert_eq!(spans(&e)[1], vec![(5, 1)]);
        assert_eq!((e.layer, e.frame()), (2, 20));
        assert!(e.undo());
        // on a group: above it, beside it (not into it); on a row in a group: in it, above that row
        e.select_layer(0);
        assert!(e.paste_rows(false));
        assert_eq!(depths(&e), [0, 1, 0, 1, 0]);
        assert!(e.undo());
        e.select_layer(1);
        assert!(e.paste_rows(false));
        assert_eq!(depths(&e), [0, 1, 2, 1, 0]);
        assert_eq!(e.layer, 1);
    }

    /// The first row's drawing on frame 1 holding layers named `names`, the top one first, layer k
    /// painted at (k, 1); a second row under it.
    fn layered(names: &[&str]) -> Editor {
        let mut e = editor(&[&[(1, 1)], &[(1, 1)]]);
        let layers: Vec<DrawingLayer> = names
            .iter()
            .enumerate()
            .map(|(k, n)| {
                let mut l = e.project.new_drawing_layer(n);
                l.pixels.paste(k as i32, 1, 1, 1, &[0, 0, 0, 255]);
                l
            })
            .collect();
        e.clip_mut().unwrap().layers[0].drawings[0].layers = layers;
        e
    }

    fn layer_names(e: &Editor) -> Vec<(String, usize)> {
        e.current_drawing().map(|d| d.layers.iter().map(|l| (l.name.clone(), l.depth)).collect()).unwrap_or_default()
    }

    fn named(list: &[(&str, usize)]) -> Vec<(String, usize)> {
        list.iter().map(|(n, d)| ((*n).to_owned(), *d)).collect()
    }

    #[test]
    fn copied_layers_paste_above_the_selected_layer_for_the_transform_tool() {
        let mut e = layered(&["A", "B", "C"]);
        // A (its transparency locked, the drawing's fill reference) and C selected: the keyboard's
        // Copy takes both
        assert!(e.toggle_layer_alpha_lock(0));
        assert!(e.toggle_layer_fill_reference(0));
        e.select_drawing_layer(0);
        e.secondary_layers = vec![e.current_drawing().unwrap().layers[2].id];
        assert!(crate::keys::run(&mut e, Shortcut::Copy, 0.0));
        assert!(e.can_paste_layers() && !e.can_paste_rows() && !e.can_paste_drawings());
        // pasted above B: in their order, named as they were, the top one selected
        e.select_drawing_layer(1);
        assert!(e.paste_layers());
        assert_eq!(layer_names(&e), named(&[("A", 0), ("A", 0), ("C", 0), ("B", 0), ("C", 0)]));
        assert_eq!((e.selected_drawing_layer(), e.tool()), (1, Tool::Pointer));
        let d = e.current_drawing().unwrap();
        assert!(d.layers[0].fill_reference && !d.layers[1].fill_reference);
        assert!(d.layers[0].alpha_lock && !d.layers[1].alpha_lock);
        assert_eq!(d.layers[2].pixels.pixel(2, 1)[3], 255);
        assert_ne!(d.layers[1].id, d.layers[0].id);
        assert!(e.undo());
        assert_eq!(layer_names(&e), named(&[("A", 0), ("B", 0), ("C", 0)]));
        // a locked row takes none (rows still paste above it)
        assert!(e.set_layer_locked(0, true));
        assert!(!e.can_paste_layers() && !e.paste_layers());
    }

    #[test]
    fn layers_paste_beside_the_selected_one_in_its_group_and_on_an_empty_frame_into_a_new_drawing() {
        let mut e = layered(&["G", "X", "Y"]);
        {
            let d = &mut e.clip_mut().unwrap().layers[0].drawings[0];
            d.layers[0].group = Some(Group::default());
            d.layers[1].depth = 1;
            d.settle_groups();
        }
        // the group copied with what is in it, pasted above X: in the group
        assert!(e.copy_layers(0));
        e.select_drawing_layer(1);
        assert!(e.paste_layers());
        assert_eq!(layer_names(&e), named(&[("G", 0), ("G", 1), ("X", 2), ("X", 1), ("Y", 0)]));
        assert!(e.undo());
        // on the group itself: above it, beside it
        e.select_drawing_layer(0);
        assert!(e.paste_layers());
        assert_eq!(layer_names(&e), named(&[("G", 0), ("X", 1), ("G", 0), ("X", 1), ("Y", 0)]));
        // an empty frame: the panel's empty list offers Paste, which makes a drawing there for them
        e.go_to_frame(4);
        assert!(e.layers_paste_offered());
        assert!(e.paste_layers());
        assert_eq!(spans(&e)[0].last(), Some(&(4, 1)));
        assert_eq!(layer_names(&e), named(&[("G", 0), ("X", 1), ("Layer 1", 0)]));
        assert!(!e.layers_paste_offered());
        // one undo step takes the drawing too
        assert!(e.undo());
        assert!(e.current_drawing().is_none());
    }

    #[test]
    fn the_row_and_layer_menus_copy_and_offer_paste_above_one_kind_at_a_time() {
        use crate::{LayerAction as L, RowAction as R, Session};
        let s = Session::with_canvas(200, 100, 12);
        let row = |s: &Session| s.row_menu(0).first().cloned().unwrap_or_default();
        let layer = |s: &Session| s.layer_menu(0).first().cloned().unwrap_or_default();
        assert_eq!(row(&s), [R::Rename, R::Lock, R::EnableOnionSkin, R::Copy, R::Duplicate, R::Focus]);
        assert_eq!(layer(&s), [L::Rename, L::Lock, L::Copy, L::Duplicate]);
        assert!(s.row_action(0, R::Copy));
        assert_eq!(row(&s), [R::Rename, R::Lock, R::EnableOnionSkin, R::Copy, R::PasteAbove, R::Duplicate, R::Focus]);
        assert_eq!(layer(&s), [L::Rename, L::Lock, L::Copy, L::Duplicate]);
        assert!(s.row_action(0, R::PasteAbove));
        assert_eq!(s.timeline().rows.len(), 2);
        assert!(s.layer_action(0, L::Copy));
        assert_eq!(layer(&s), [L::Rename, L::Lock, L::Copy, L::PasteAbove, L::Duplicate]);
        assert!(!row(&s).contains(&R::PasteAbove));
        assert!(s.layer_action(0, L::PasteAbove));
        assert_eq!(s.drawing_layers().len(), 2);
    }

    #[test]
    fn the_keyboard_copies_a_group_of_rows_and_rows_paste_in_another_scene() {
        let mut e = editor(&[&[], &[(1, 1)], &[(2, 1)]]);
        group_rows(&mut e, 0, 1, Group::default());
        // a group of rows selected: Duplicate copies and pastes it (with what is in it) above itself
        e.select_layer(0);
        assert!(crate::keys::run(&mut e, Shortcut::Duplicate, 0.0));
        assert_eq!(names(&e), ["R1", "R2", "R1", "R2", "R3"]);
        assert_eq!((depths(&e), e.layer), (vec![0, 1, 0, 1, 0], 0));
        // Copy Animation Layer takes the selected row; in another scene Paste puts it there
        e.select_layer(4);
        assert!(crate::keys::run(&mut e, Shortcut::CopyAnimationLayer, 0.0));
        assert!(e.add_scene());
        assert!(crate::keys::run(&mut e, Shortcut::Paste, 0.0));
        assert_eq!(names(&e), ["R3", "Layer 1"]);
        assert_eq!(painted(&e)[0], vec![2]);
    }

    #[test]
    fn with_merge_after_pasting_one_pasted_layer_merges_down_when_the_transform_tool_is_put_away() {
        let mut e = layered(&["A", "B"]);
        e.set_merge_after_paste(true);
        assert!(e.copy_layers(0));
        e.select_drawing_layer(1);
        assert!(e.paste_layers());
        assert_eq!(layer_names(&e), named(&[("A", 0), ("A", 0), ("B", 0)]));
        assert!(!e.pick_tool(Tool::Brush));
        assert_eq!(layer_names(&e), named(&[("A", 0), ("B", 0)]));
        let d = e.current_drawing().unwrap();
        assert!(d.layers[1].pixels.pixel(0, 1)[3] > 0 && d.layers[1].pixels.pixel(1, 1)[3] > 0);
        // two layers pasted stay as they are
        e.select_drawing_layer(0);
        e.secondary_layers = vec![e.current_drawing().unwrap().layers[1].id];
        assert!(e.copy_layers(0));
        assert!(e.paste_layers());
        assert!(!e.pick_tool(Tool::Brush));
        assert_eq!(layer_names(&e).len(), 4);
    }

    /// A paste undone is waited for no longer: the layer made next, which takes the id the pasted
    /// one had, stays a layer of its own when the transform tool is put away.
    #[test]
    fn a_paste_undone_merges_no_layer_made_after_it_when_the_transform_tool_is_put_away() {
        let mut e = layered(&["A", "B"]);
        e.set_merge_after_paste(true);
        assert!(e.copy_layers(0));
        e.select_drawing_layer(1);
        assert!(e.paste_layers());
        let pasted = e.current_drawing().unwrap().layers[1].id;
        assert!(e.undo());
        assert_eq!(layer_names(&e).len(), 2);
        assert!(e.add_drawing_layer());
        assert!(e.current_drawing().unwrap().layers.iter().any(|l| l.id == pasted), "the id is taken again");
        assert!(!e.pick_tool(Tool::Brush));
        assert_eq!(layer_names(&e).len(), 3);
    }

    /// A picture copied in another app is pasted while it is newer than what was copied here: as
    /// a layer of its own above the selected one, one undo step.
    #[test]
    fn a_picture_copied_in_another_app_is_pasted_while_it_is_the_newest_copy() {
        use crate::library_import::Picture;
        let mut e = Editor::new(Project::new("t", 200, 100, 24));
        e.set_viewport(crate::editor::Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        let red = Picture { width: 4, height: 2, frames: vec![([255, 0, 0, 255].repeat(8), 0)] };
        // nothing copied anywhere: no Paste
        assert!(!e.can_paste());
        // another app copied a picture: Paste offered, and asks the interface for it
        e.note_system_picture(Some(7));
        assert!(e.can_paste() && e.system_picture_first());
        assert!(!e.paste() && e.take_system_paste());
        assert!(!e.take_system_paste(), "asked once");
        // handed over: a new layer above the selected one, the transform tool picked
        assert!(e.paste_picture(&red));
        let d = e.current_drawing().unwrap();
        let l = &d.layers[e.selected_drawing_layer()];
        assert!(l.name.starts_with(PASTED_PICTURE), "{}", l.name);
        assert_eq!(l.pixels.pixel(98, 49), [255, 0, 0, 255], "centred");
        assert_eq!(l.pixels.pixel(10, 10), [0, 0, 0, 0]);
        assert_eq!(e.tool(), Tool::Pointer);
        let layers = d.layers.len();
        // one undo step, named
        assert!(e.undo());
        assert!(e.take_notice().is_some_and(|n| n.contains("Layers Pasted")));
        assert!(e.current_drawing().is_none_or(|d| d.layers.len() < layers));
        assert!(e.redo());
        // a copy made here after it wins over it; the same picture told again changes nothing
        e.pick_tool(Tool::Brush);
        assert!(e.copy_layers(e.selected_drawing_layer()));
        assert!(!e.system_picture_first());
        e.note_system_picture(Some(7));
        assert!(!e.system_picture_first());
        // a new copy in the other app wins again; none there any more: nothing
        e.note_system_picture(Some(8));
        assert!(e.system_picture_first());
        e.note_system_picture(None);
        assert!(!e.system_picture_first());
    }

    use tooncraft_engine::projfile::Kind;

    /// A rig of one bone down a bar from (45, 20), 60 long, bound to `bound` (file names), turned
    /// 0.8 further at its first frame by its key.
    fn bar_rig(p: &mut Project, bound: Vec<String>) -> tooncraft_engine::effects::Effect {
        use std::f32::consts::FRAC_PI_2;
        use tooncraft_engine::bones::{self, Bone, Bones};
        use tooncraft_engine::easing::Easing;
        use tooncraft_engine::effects::{self, Effect, EffectKind};
        use tooncraft_engine::keyframes::{self, KeyValue};
        let mut fx = Effect::new(p.new_id(), effects::BONES);
        let mut bone = Bone::new("B1", bones::NONE, Vec2::new(45.0, 20.0));
        bone.rotation = FRAC_PI_2;
        bone.length = 60.0;
        bone.bound_layers = bound;
        fx.kind = EffectKind::Bones(Bones { bones: vec![bone], ..Bones::default() });
        let turn = fx.keyframes.channel_mut(&bones::channel(bones::ROTATION, 0), keyframes::FLOAT).unwrap();
        turn.set(0, KeyValue::Float(FRAC_PI_2 + 0.8), &Easing::default());
        fx
    }

    /// A drawing over frames 1–2 whose layer holds a black bar at (40..50, 20..80).
    fn bar_drawing(p: &mut Project) -> Drawing {
        let mut d = p.new_drawing(1, 2);
        d.layers[0].pixels.paste(40, 20, 10, 60, &[0, 0, 0, 255].repeat(600));
        d
    }

    /// A `w` × `h` project whose only row, "Rig", holds the bar bent by a rig on the row whose bone
    /// is bound to the bar's layer.
    fn rigged_row(w: u32, h: u32) -> Project {
        let mut p = Project::new("rig", w, h, 24);
        let mut row = p.new_animation_layer("Rig");
        let d = bar_drawing(&mut p);
        let bar = p.file.uuid(Kind::Object, d.layers[0].id);
        row.drawings = vec![d];
        let fx = bar_rig(&mut p, vec![bar]);
        row.effects.push(fx);
        p.scenes[0].layers = vec![row];
        p
    }

    /// As [`rigged_row`], the rig on a group of layers in the drawing holding the bar.
    fn rigged_group(w: u32, h: u32) -> Project {
        let mut p = Project::new("rig", w, h, 24);
        let mut row = p.new_animation_layer("Rig");
        let mut d = bar_drawing(&mut p);
        let bar = p.file.uuid(Kind::Object, d.layers[0].id);
        let mut group = p.new_layer_group("Arm");
        let fx = bar_rig(&mut p, vec![bar]);
        group.effects.push(fx);
        d.layers[0].depth = 1;
        d.layers.insert(0, group);
        row.drawings = vec![d];
        p.scenes[0].layers = vec![row];
        p.scenes[0].settle_groups();
        p
    }

    /// The box round the dark pixels row `id` alone shows at frame 1, drawn as an export draws it
    /// (`[x0, y0, x1, y1]`).
    fn shown_alone(e: &Editor, id: Id) -> Option<[u32; 4]> {
        use tooncraft_engine::export::render::{Resampling, frame};
        let mut clip = e.clip().unwrap().clone();
        for r in &mut clip.layers {
            r.visible = r.id == id;
        }
        let (w, h) = e.canvas_size();
        let rgba = frame(&clip, &e.project.file, 1, (w, h), w, h, Resampling::Standard, 4096);
        let mut b: Option<[u32; 4]> = None;
        for (i, px) in rgba.chunks(4).enumerate() {
            if px[3] > 128 && px[0] < 128 {
                let (x, y) = (i as u32 % w, i as u32 / w);
                let r = b.unwrap_or([x, y, x + 1, y + 1]);
                b = Some([r[0].min(x), r[1].min(y), r[2].max(x + 1), r[3].max(y + 1)]);
            }
        }
        b
    }

    /// Where the bar rests, unbent.
    const REST: [u32; 4] = [40, 20, 50, 80];

    /// The bar as its rig bends it in a fresh `rigged_row` (or `rigged_group`) project: well wider
    /// than it rests.
    fn bent(p: Project) -> Option<[u32; 4]> {
        let e = Editor::new(p);
        let b = shown_alone(&e, e.clip().unwrap().layers[0].id);
        assert!(b.is_some_and(|b| b[2] - b[0] > 25 && b != REST), "the rig bends the bar: {b:?}");
        println!("the bar bent: {b:?} (at rest {REST:?})");
        b
    }

    /// The names the first bone of row `id`'s rig (on the row, else on its drawing's first layer)
    /// is bound to, and the file name of the bar's layer of that row.
    fn bound(e: &Editor, id: Id) -> (Vec<String>, String) {
        let r = e.clip().unwrap().layers.iter().find(|r| r.id == id).unwrap();
        let d = &r.drawings[0];
        let effects = if r.effects.is_empty() { &d.layers[0].effects } else { &r.effects };
        let rig = tooncraft_engine::bones::rig_of(effects).unwrap().0;
        let bar = d.layers.iter().find(|l| !l.is_group() && !l.pixels.is_clear()).unwrap();
        (rig.bones[0].bound_layers.clone(), e.project.file.uuid(Kind::Object, bar.id))
    }

    #[test]
    fn a_rigged_row_pasted_or_duplicated_in_its_project_is_bent_by_its_own_bones() {
        let want = bent(rigged_row(200, 160));
        let mut e = Editor::new(rigged_row(200, 160));
        let original = e.clip().unwrap().layers[0].id;
        assert!(e.copy_rows(0));
        assert!(e.paste_rows(false));
        let pasted = e.clip().unwrap().layers[e.layer].id;
        assert_ne!(pasted, original);
        // bent as the original is, bound to its own bar (as the original stays bound to its)
        assert_eq!((shown_alone(&e, pasted), shown_alone(&e, original)), (want, want));
        let (names, bar) = bound(&e, pasted);
        assert_eq!(names, vec![bar]);
        let (names, bar) = bound(&e, original);
        assert_eq!(names, vec![bar]);
        // duplicated: the same
        let row = e.clip().unwrap().layers.iter().position(|r| r.id == original).unwrap();
        assert!(e.duplicate_layer(row));
        let copy = e.clip().unwrap().layers[row].id;
        assert_ne!(copy, original);
        assert_eq!(shown_alone(&e, copy), want);
    }

    #[test]
    fn a_rigged_row_pasted_into_another_project_of_any_size_is_bent_by_its_own_bones() {
        let want = bent(rigged_row(200, 160));
        let mut e = Editor::new(rigged_row(200, 160));
        assert!(e.copy_rows(0));
        // the same size, larger, smaller (the bar and its bend still on it)
        for (w, h) in [(200, 160), (320, 240), (120, 100)] {
            e.open(Project::new("other", w, h, 24), &EditState::default());
            assert!(e.paste_rows(false));
            let pasted = e.clip().unwrap().layers[e.layer].id;
            assert_eq!(shown_alone(&e, pasted), want, "{w} × {h}");
            let (names, bar) = bound(&e, pasted);
            assert_eq!(names, vec![bar], "{w} × {h}");
            // undone and redone, the same
            assert!(e.undo() && e.redo());
            assert_eq!(shown_alone(&e, pasted), want, "{w} × {h}, redone");
        }
    }

    #[test]
    fn rigged_layers_and_drawings_pasted_into_another_project_are_bent_by_their_own_bones() {
        let want = bent(rigged_group(200, 160));
        // the group of layers with the bar in it, copied by the Layers panel
        let mut e = Editor::new(rigged_group(200, 160));
        assert!(e.copy_layers(0));
        e.open(Project::new("other", 320, 240, 24), &EditState::default());
        assert!(e.paste_layers());
        let row = e.clip().unwrap().layers[e.layer].id;
        assert_eq!(shown_alone(&e, row), want);
        let (names, bar) = bound_in_group(&e, row);
        assert_eq!(names, vec![bar]);
        // the drawing, copied by the drawing menu, into a smaller one
        e.open(rigged_group(200, 160), &EditState::default());
        assert!(e.copy_drawings());
        let mut p = Project::new("small", 120, 100, 24);
        p.scenes[0].layers[0].drawings.clear();
        e.open(p, &EditState::default());
        assert!(e.paste_drawings());
        let row = e.clip().unwrap().layers[e.layer].id;
        assert_eq!(shown_alone(&e, row), want);
        let (names, bar) = bound_in_group(&e, row);
        assert_eq!(names, vec![bar]);
    }

    /// The names the first bone of the rig on the first group of layers of row `id`'s first
    /// drawing is bound to, and the file name of the bar's layer.
    fn bound_in_group(e: &Editor, id: Id) -> (Vec<String>, String) {
        let r = e.clip().unwrap().layers.iter().find(|r| r.id == id).unwrap();
        let d = &r.drawings[0];
        let group = d.layers.iter().find(|l| l.is_group()).unwrap();
        let rig = tooncraft_engine::bones::rig_of(&group.effects).unwrap().0;
        let bar = d.layers.iter().find(|l| !l.is_group() && !l.pixels.is_clear()).unwrap();
        (rig.bones[0].bound_layers.clone(), e.project.file.uuid(Kind::Object, bar.id))
    }

    #[test]
    fn a_row_pasted_into_another_project_follows_no_row_that_only_has_its_parents_id() {
        // a row that follows the project's first row in the transform hierarchy
        let mut p = Project::new("source", 16, 16, 24);
        let child = p.new_animation_layer("Child");
        let child_id = child.id;
        let c = p.scenes.first_mut().unwrap();
        let parent = c.layers[0].id;
        c.layers.insert(0, child);
        c.hierarchy.add(parent, None, 0);
        c.hierarchy.add(child_id, Some(parent), 0);
        let mut e = Editor::new(p);
        assert!(e.copy_rows(0));
        // pasted where it was copied, the copy follows the row its original follows
        assert!(e.paste_rows(false));
        let pasted = e.clip().unwrap().layers[e.layer].id;
        assert_ne!(pasted, child_id);
        assert_eq!(e.clip().unwrap().hierarchy.parent_of(pasted), Some(parent));
        // another project numbers its own first row the same: there the copy follows nothing
        let other = Project::new("other", 16, 16, 24);
        assert_eq!(other.scenes[0].layers[0].id, parent);
        e.open(other, &EditState::default());
        assert!(e.paste_rows(false));
        let pasted = e.clip().unwrap().layers[e.layer].id;
        assert_eq!(e.clip().unwrap().hierarchy.parent_of(pasted), None);
    }
}
