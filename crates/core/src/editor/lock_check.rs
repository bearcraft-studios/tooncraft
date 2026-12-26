//! What a press or an action of the person's can't work on, and why: its layer or its row is
//! locked or hidden, the background is the row selected (it holds only a color), or the smudge has
//! nothing it can smear. The alert (see [`Editor::locked_prompt`]) then asks to unlock it, show it
//! and so on. This is the one place it is decided; what the app does by itself, and plugins, call
//! the edits themselves and are never asked.
//!
//! Only a thing's own switches count, not those of the groups it is in: a layer in a locked group
//! is painted on. The row is looked at before the layer, and locked before hidden. The alert's
//! button changes the switch alone: the stroke or the action is made again by the person.

use tooncraft_engine::brush::BrushMode;
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::groups;
use tooncraft_engine::project::{Drawing, Id};

use super::groups::{LockedGroup, Refused};
use super::keys::HomeOf;
use super::reorder::LayerList;
use super::{Editor, Tool};

/// An action of the person's that a locked (or hidden) row or layer refuses.
#[derive(Clone, Debug)]
pub(crate) enum Action {
    /// Something put on or taken off the selected row alone: a layer added to its drawing, a
    /// drawing added, split or deleted.
    OnRow,
    /// A drawing added or lengthened on each selected row.
    OnRows,
    /// Duplicate Drawing: as [`Action::OnRows`], but with several drawings selected it asks for
    /// itself (see [`Editor::duplicate_drawing`]).
    DuplicateDrawing,
    /// The selected drawings deleted.
    DeleteDrawings,
    /// Entry `index` of the list deleted, with those selected beside it or (`alone`) by itself.
    /// What is hidden is deleted without a word.
    Delete { list: LayerList, index: usize, alone: bool },
    /// The pixels of layer `0` of the current drawing cleared.
    ClearPixels(usize),
    /// Cut on layer `0`: what is selected on it, else the layer.
    Cut(usize),
    /// The trash tapped (see [`Editor::trash`]), `0` as it takes it.
    Trash(Option<bool>),
    /// Keys put in or taken out in the selected property rows.
    EditKeys,
}

/// Why something `locked` and `visible` or not is refused, `hidden_too` when what is hidden is.
fn why(locked: bool, visible: bool, hidden_too: bool) -> Option<Refused> {
    match (locked, visible) {
        (true, _) => Some(Refused::Locked),
        (false, false) if hidden_too => Some(Refused::Hidden),
        _ => None,
    }
}

impl Editor {
    /// Why nothing is done on row `index` (the paper's at the place after the last), if so.
    pub(super) fn row_refusal(&self, index: usize, hidden_too: bool) -> Option<LockedGroup> {
        let clip = self.clip()?;
        if index == clip.layers.len() {
            let why = why(clip.paper.locked, true, false)?;
            return Some(LockedGroup { list: LayerList::Rows, id: clip.id, why });
        }
        let row = clip.layers.get(index)?;
        // (a transform layer shows nothing anyway: hidden, it is worked on)
        let why = why(row.locked, row.visible || row.transform_layer.is_some(), hidden_too)?;
        Some(LockedGroup { list: LayerList::Rows, id: row.id, why })
    }

    /// Why nothing is done on layer `index` of the current drawing, if so.
    pub(super) fn layer_refusal(&self, index: usize, hidden_too: bool) -> Option<LockedGroup> {
        let l = self.current_drawing()?.layers.get(index)?;
        let why = why(l.locked, l.visible, hidden_too)?;
        Some(LockedGroup { list: LayerList::DrawingLayers, id: l.id, why })
    }

    /// Shows the alert of `refused`.
    pub(crate) fn show_refusal(&mut self, refused: LockedGroup) {
        self.locked_prompt = Some(refused);
        self.changed();
    }

    /// Shows the alert of `refused`, if there is one; whether there was.
    fn refuse(&mut self, refused: Option<LockedGroup>) -> bool {
        let Some(refused) = refused else { return false };
        self.show_refusal(refused);
        true
    }

    /// Refuses an edit adding a layer to the selected row's drawing when the row is locked or
    /// hidden: the alert asks to unlock (or show) it. Whether it was refused.
    pub(super) fn refuse_row_edit(&mut self) -> bool {
        self.refuse(self.row_refusal(self.layer, true))
    }

    /// Refuses an edit of layer `index` of the current drawing when it is locked or hidden (its own
    /// switches): the alert asks to unlock (or show) it. Whether it was refused.
    pub(super) fn refuse_layer_edit(&mut self, index: usize) -> bool {
        self.refuse(self.layer_refusal(index, true))
    }

    /// Refuses `action` when what it works on is locked or hidden: nothing is done, the alert asks
    /// to unlock (or show) the first such row or layer. Whether it was refused.
    pub(crate) fn refuse_action(&mut self, action: Action) -> bool {
        self.refuse(self.action_refusal(action))
    }

    fn action_refusal(&self, action: Action) -> Option<LockedGroup> {
        match action {
            Action::OnRow => self.row_refusal(self.layer, true),
            Action::DuplicateDrawing if self.chosen_drawings().len() >= 2 => None,
            Action::OnRows | Action::DuplicateDrawing => {
                self.drawing_rows().into_iter().find_map(|k| self.row_refusal(k, true))
            }
            Action::DeleteDrawings => {
                let chosen = self.chosen_drawings();
                let rows = &self.clip()?.layers;
                (0..rows.len())
                    .filter(|&k| rows.get(k).is_some_and(|r| r.drawings.iter().any(|d| chosen.contains(&d.id))))
                    .find_map(|k| self.row_refusal(k, true))
            }
            Action::Delete { list, index, alone } => {
                let targets = if alone { vec![index] } else { self.acting_on(list, index) };
                match list {
                    LayerList::Rows => targets.into_iter().find_map(|k| self.row_refusal(k, false)),
                    LayerList::DrawingLayers => self
                        .row_refusal(self.layer, false)
                        .or_else(|| targets.into_iter().find_map(|k| self.layer_refusal(k, false))),
                    LayerList::Bones | LayerList::Scenes | LayerList::Effects | LayerList::RowEffects => None,
                }
            }
            Action::ClearPixels(index) => {
                self.current_drawing()?.layers.get(index).filter(|l| l.is_pixel())?;
                self.row_refusal(self.layer, true).or_else(|| self.layer_refusal(index, true))
            }
            Action::Cut(index) if self.has_selection() => {
                self.row_refusal(self.layer, true).or_else(|| self.layer_refusal(index, true))
            }
            Action::Cut(index) => {
                self.action_refusal(Action::Delete { list: LayerList::DrawingLayers, index, alone: true })
            }
            Action::Trash(properties) => {
                let layer = self.selected_drawing_layer();
                self.action_refusal(if self.quick_delete_rows {
                    Action::Delete { list: LayerList::Rows, index: self.layer, alone: false }
                } else if self.trash_effect(properties).is_some() {
                    return None;
                } else if self.has_selection() {
                    Action::ClearPixels(layer)
                } else {
                    Action::Delete { list: LayerList::DrawingLayers, index: layer, alone: false }
                })
            }
            Action::EditKeys => self.picked_homes().into_iter().find_map(|home| {
                self.row_refusal(home.row, true).or_else(|| {
                    let HomeOf::Layer { drawing, layer } = home.of else { return None };
                    let l = self.clip()?.layers.get(home.row)?.drawings.get(drawing)?.layers.get(layer)?;
                    let here = self.current_drawing().is_some_and(|d| d.layers.iter().any(|o| o.id == l.id));
                    let why = why(l.locked, l.visible, true).filter(|_| here)?;
                    Some(LockedGroup { list: LayerList::DrawingLayers, id: l.id, why })
                })
            }),
        }
    }

    // ---- presses on the canvas ----

    /// Why a press at screen point `at` would do nothing with the tool in hand, if that is
    /// something to tell the person. None for a press that is something else's (a guide's, the
    /// crop's, a shape being edited) and for the tools that work whatever is locked.
    pub(crate) fn press_refusal(&self, at: Vec2) -> Option<LockedGroup> {
        if self.tool_resting
            || self.crop.is_some()
            || self.edit_shape_button() == Some(true)
            || self.guide_takes(at)
            || self.gradient_tool_on()
        {
            return None;
        }
        let layer = self.selected_drawing_layer();
        match self.tool {
            Tool::Brush | Tool::Eraser | Tool::Smudge => self
                .paper_refusal()
                .or_else(|| self.smudge_refusal())
                .or_else(|| self.row_refusal(self.layer, true))
                .or_else(|| self.layer_refusal(layer, true).filter(|_| self.paints_on_chosen())),
            Tool::Fill => self
                .paper_refusal()
                .or_else(|| self.row_refusal(self.layer, true))
                .or_else(|| self.layer_refusal(layer, true)),
            // (a hidden path is drawn on beside; a new path needs its row to show)
            Tool::Path if !self.playing() => self
                .paper_refusal()
                .or_else(|| self.row_refusal(self.layer, self.editable_path().is_none()))
                .or_else(|| self.layer_refusal(layer, false)),
            Tool::Bone if !self.playing() => {
                let host = self.rig_host()?;
                self.row_refusal(self.layer, false).or_else(|| self.layer_refusal(layer, false).filter(|_| !host.row))
            }
            // (a tap on no text, none being typed: it puts a new one in)
            Tool::Text if self.text_edit_index().is_none() && self.text_layer_at(at).is_none() => {
                self.paper_refusal().or_else(|| self.row_refusal(self.layer, true))
            }
            _ => None,
        }
    }

    /// The paper selected: locked, it asks to be unlocked as any row; else its alert offers a layer
    /// to draw on.
    fn paper_refusal(&self) -> Option<LockedGroup> {
        if !self.paper_selected() {
            return None;
        }
        let id = self.clip()?.id;
        self.row_refusal(self.layer, true).or(Some(LockedGroup { list: LayerList::Rows, id, why: Refused::Paper }))
    }

    /// The smudge on a layer it can't smear (a text, a symbol, a group that isn't all paths).
    fn smudge_refusal(&self) -> Option<LockedGroup> {
        if self.tool != Tool::Smudge {
            return None;
        }
        let (d, k) = (self.current_drawing()?, self.selected_drawing_layer());
        let l = d.layers.get(k)?;
        let smears = l.is_pixel() || l.is_vector() || l.is_path() || d.is_vector_group(k);
        (!smears && self.can_rasterize_layer(k)).then_some(LockedGroup {
            list: LayerList::DrawingLayers,
            id: l.id,
            why: Refused::NeedsPixels,
        })
    }

    /// Whether the tool in hand paints on the layer selected (its own switches count then), rather
    /// than on a new layer beside it.
    fn paints_on_chosen(&self) -> bool {
        self.current_drawing().is_some_and(|d| self.paints_on(d, self.selected_drawing_layer()))
    }

    /// Whether a stroke of the painting tool in hand goes on layer `k` of `d`: the eraser's and the
    /// smudge's always; a pixel brush's on a pixel layer, a vector brush's on a vector or path layer
    /// or a vector group. Else a new layer is made for it.
    pub(super) fn paints_on(&self, d: &Drawing, k: usize) -> bool {
        let Some(l) = d.layers.get(k) else { return false };
        if self.tool != Tool::Brush || l.is_untyped() {
            return true;
        }
        if self.brush().mode == BrushMode::Pixel {
            l.is_pixel()
        } else {
            l.is_vector() || l.is_path() || d.is_vector_group(k)
        }
    }

    // ---- a tool picked ----

    /// Picks `tool` for the person (the bar, a shortcut), as [`Editor::pick_tool`] or, with `tap`, as
    /// [`Editor::tap_tool`]: newly taken up with nothing to work on because it is locked or hidden,
    /// the alert says so.
    pub(crate) fn take_tool(&mut self, tool: Tool, tap: bool) -> bool {
        let again = if tap { self.tap_tool(tool) } else { self.pick_tool(tool) };
        if !again && self.tool == tool {
            self.refuse(self.tool_refusal());
        }
        again
    }

    /// Why the tool just taken up has nothing to work on: the transform tool with anything selected
    /// locked or hidden, the path tool on such a path layer, the text tool on such a text.
    fn tool_refusal(&self) -> Option<LockedGroup> {
        let clip = self.clip()?;
        let row = clip.layers.get(self.layer)?;
        let own = |k: usize| self.row_refusal(k, true);
        let layer = |k: usize| self.layer_refusal(k, true);
        let chosen = self.selected_drawing_layer();
        let l = self.current_drawing().and_then(|d| d.layers.get(chosen));
        match self.tool {
            Tool::Pointer if !row.is_video() && !row.sound => {
                let whole = row.is_group() || row.is_camera() || row.transform_layer.is_some();
                if !whole && l.is_none() {
                    return None;
                }
                let rows = self.acting_on(LayerList::Rows, self.layer);
                rows.into_iter()
                    .find_map(own)
                    .or_else(|| self.acting_on(LayerList::DrawingLayers, chosen).into_iter().find_map(layer))
            }
            Tool::Path if l.is_some_and(|l| l.is_path()) => own(self.layer).or_else(|| layer(chosen)),
            Tool::Text if l.is_some_and(|l| l.is_text()) => own(self.layer).or_else(|| layer(chosen)),
            _ => None,
        }
    }

    /// What the delete key trashes: as the trash, the selected effect found in whichever list holds
    /// it (see [`Editor::quick_delete`]).
    pub(crate) fn trash_effect_anywhere(&self) -> Option<bool> {
        Some(self.trash_effect(Some(true)).is_some())
    }

    // ---- the background's alert ----

    /// The row the background's alert offers to draw on: the nearest above it that shows, is
    /// unlocked and holds drawings.
    fn row_to_draw_on(&self) -> Option<usize> {
        let rows = &self.clip()?.layers;
        (0..rows.len()).rev().find(|&k| {
            rows.get(k).is_some_and(|r| r.visible && !r.locked && r.holds_drawings() && !r.sound)
                && !groups::hidden_by(rows, k, |g| !g.visible || g.group.is_some_and(|g| g.collapsed))
        })
    }

    /// The name of the row the background's alert offers to draw on; none when it offers a new one.
    pub(crate) fn row_offered(&self) -> Option<&str> {
        let k = self.row_to_draw_on()?;
        self.clip()?.layers.get(k).map(|r| r.name.as_str())
    }

    /// The background's alert answered: the row it offered selected, or a new one added.
    pub(super) fn go_to_a_row_to_draw_on(&mut self) -> bool {
        match self.row_to_draw_on() {
            Some(k) => {
                self.select_layer(k);
                true
            }
            None => self.add_layer(),
        }
    }

    /// Whether `id` in the rows' list is the paper's.
    pub(super) fn is_paper_id(&self, id: Id) -> bool {
        self.clip().is_some_and(|c| c.id == id)
    }
}

#[cfg(test)]
mod tests;
