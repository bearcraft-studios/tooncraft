//! The Effects card's actions: a second tap on the selected effect's row opens Rename, Copy,
//! Paste, Deselect | Delete | Rasterize Effects; a tap on the card's header Paste | Rasterize
//! Effects (each where it applies). Copy, Deselect and Delete act on the selected effect and those
//! selected beside it (see `effect_list`). Copied effects are the clipboard's one kind (copying them drops
//! copied layers, rows or drawings, and the reverse); pasted ones go right under the tapped effect
//! (at the end from the header), on this layer or another that takes them. Rasterize Effects draws
//! a drawing layer with its shown effects at the current frame into a new pixel layer in its place
//! (its name and switches; 100 %, Normal, unmoved, no keys, no effects).

use crate::editor::Step;
use tooncraft_engine::effects::Effect;
use tooncraft_engine::groups::block_end;
use tooncraft_engine::project::Id;

use super::Editor;
use super::clipboard::Copied;

/// The Effects card's actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum EffectAction {
    Rename,
    Copy,
    Paste,
    Deselect,
    Delete,
    RasterizeEffect,
    RasterizeEffects,
}

/// What an action reads as in the menu.
#[uniffi::export]
pub fn effect_action_label(action: EffectAction) -> String {
    match action {
        EffectAction::Rename => "Rename",
        EffectAction::Copy => "Copy",
        EffectAction::Paste => "Paste",
        EffectAction::Deselect => "Deselect",
        EffectAction::Delete => "Delete",
        EffectAction::RasterizeEffect => "Rasterize Effect",
        EffectAction::RasterizeEffects => "Rasterize Effects",
    }
    .to_owned()
}

/// Each action's icon in the menu.
#[uniffi::export]
pub fn effect_action_icon(action: EffectAction) -> crate::icons::Icon {
    use crate::icons::Icon;
    match action {
        EffectAction::Rename => Icon::ActionRename,
        EffectAction::Copy => Icon::ActionCopy,
        EffectAction::Paste => Icon::ActionPaste,
        EffectAction::Deselect => Icon::ClearSelection,
        EffectAction::Delete => Icon::Trash,
        EffectAction::RasterizeEffect | EffectAction::RasterizeEffects => Icon::BadgePixel,
    }
}

/// The menu's width and its rows' height (points); it opens left of the Properties panel, its
/// arrow's tip on the tapped row's left edge (the header's: this far into the card, at its title),
/// its card this far left of the tip, centred on the row's (or header's) middle.
pub const EFFECT_MENU_WIDTH: f32 = 230.0;
pub const EFFECT_MENU_ROW: f32 = 38.0;
pub const EFFECT_MENU_HEADER_X: f32 = 9.0;
pub const EFFECT_MENU_GAP: f32 = 12.0;
/// The box each action's icon is drawn in (the captures' icons about 20 across).
pub const EFFECT_MENU_ICON: f32 = 42.0;

/// The menu's measures, for an interface that can't read the constants.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct EffectMenuSizes {
    pub width: f32,
    pub row: f32,
    pub header_x: f32,
    pub gap: f32,
    pub icon: f32,
}

#[uniffi::export]
pub fn effect_menu_sizes() -> EffectMenuSizes {
    EffectMenuSizes {
        width: EFFECT_MENU_WIDTH,
        row: EFFECT_MENU_ROW,
        header_x: EFFECT_MENU_HEADER_X,
        gap: EFFECT_MENU_GAP,
        icon: EFFECT_MENU_ICON,
    }
}

/// The menu's card for `groups` groups of `rows` rows in all, its arrow's tip at `anchor_x`,
/// `anchor_y` (see [`EFFECT_MENU_GAP`]), kept 10 inside the screen's `top` and `bottom`.
#[uniffi::export]
pub fn effect_menu_card(
    anchor_x: f32,
    anchor_y: f32,
    groups: u32,
    rows: u32,
    top: f32,
    bottom: f32,
) -> crate::alert::Bounds {
    use crate::chrome::{MENU_GAP, MENU_PAD};
    let height =
        2.0 * MENU_PAD + rows as f32 * EFFECT_MENU_ROW + groups.saturating_sub(1) as f32 * (2.0 * MENU_GAP + 1.0);
    let y = (anchor_y - height / 2.0).min(bottom - height - 10.0).max(top + 10.0);
    crate::alert::Bounds { x: anchor_x - EFFECT_MENU_GAP - EFFECT_MENU_WIDTH, y, width: EFFECT_MENU_WIDTH, height }
}

impl Editor {
    /// The actions on the shown layer's (`row`: the selected row's) effects: from the selected
    /// effect's row (`header` false) or from the card's header.
    pub fn effect_menu(&self, row: bool, header: bool) -> Vec<Vec<EffectAction>> {
        use EffectAction as A;
        let paste = self.can_paste_effects(row);
        let rasterize = !row && self.can_rasterize_effects();
        let mut groups = if header {
            vec![if paste { vec![A::Paste] } else { Vec::new() }]
        } else {
            let mut first = vec![A::Rename, A::Copy];
            if paste {
                first.push(A::Paste);
            }
            first.push(A::Deselect);
            vec![first, vec![A::Delete]]
        };
        if rasterize {
            groups.push(vec![if header { A::RasterizeEffects } else { A::RasterizeEffect }]);
        }
        groups.retain(|g| !g.is_empty());
        groups
    }

    /// Runs `action` on the shown layer's effects (the selected effect's for the row's actions:
    /// Copy, Deselect and Delete take the effects selected beside it along). Rename is the
    /// interface's (it edits the row's name; then [`Editor::rename_effect`]).
    pub fn effect_action(&mut self, row: bool, action: EffectAction) -> bool {
        match action {
            EffectAction::Rename => false,
            EffectAction::Copy => self.copy_effect(row),
            EffectAction::Paste => self.paste_effects(row),
            EffectAction::Deselect => {
                let had = self.effect_pick.is_some();
                self.select_effect(None);
                had
            }
            EffectAction::Delete => self.delete_chosen_effects(row),
            EffectAction::RasterizeEffect => self.rasterize_selected_effect(),
            EffectAction::RasterizeEffects => self.rasterize_effects(),
        }
    }

    /// Renames effect `id` of the shown layer: one undo step.
    pub fn rename_effect(&mut self, row: bool, id: Id, name: &str) -> bool {
        let name = name.trim().to_owned();
        if name.is_empty() {
            return false;
        }
        self.step(Step::EffectRenamed, |e| {
            let Some(fx) = e.effect_list_mut(row).and_then(|l| l.iter_mut().find(|x| x.id == id)) else {
                return false;
            };
            let changed = fx.name != name;
            fx.name = name;
            changed
        })
    }

    /// Copy: the selected effect and those selected beside it, in the list's order.
    fn copy_effect(&mut self, row: bool) -> bool {
        let chosen = self.chosen_effects(row);
        let copied: Vec<Effect> = self
            .effect_list(row)
            .map_or_else(Vec::new, |l| l.iter().filter(|x| chosen.contains(&x.id)).cloned().collect());
        if copied.is_empty() {
            return false;
        }
        self.put_on_clipboard(Copied::Effects(copied));
        true
    }

    /// Whether the clipboard holds effects the shown layer takes, and it can be changed.
    fn can_paste_effects(&self, row: bool) -> bool {
        let Some(Copied::Effects(list)) = &self.clipboard else { return false };
        let locked = match self.clip() {
            Some(c) if self.paper_selected() => c.paper.locked,
            c => c.and_then(|c| c.layers.get(self.layer)).is_none_or(|r| r.locked),
        };
        !locked && self.effect_list(row).is_some() && list.iter().all(|fx| self.takes_effect(row, fx.kind.file_kind()))
    }

    /// Paste: the copied effects with new ids, right under the selected effect (at the end when
    /// none is), the first of them selected. One undo step.
    fn paste_effects(&mut self, row: bool) -> bool {
        if !self.can_paste_effects(row) {
            return false;
        }
        let Some(Copied::Effects(list)) = self.clipboard.clone() else { return false };
        let pick = self.effect_pick;
        let mut copies: Vec<Effect> = list;
        self.project.renew_effects(&mut copies);
        let first = copies.first().map(|fx| fx.id);
        let done = self.step(Step::EffectsPasted, |e| {
            let Some(l) = e.effect_list_mut(row) else { return false };
            let at = pick.and_then(|id| l.iter().position(|x| x.id == id)).map_or(l.len(), |i| i + 1);
            for (k, fx) in copies.into_iter().enumerate() {
                l.insert((at + k).min(l.len()), fx);
            }
            true
        });
        if done {
            self.set_effect_pick(first);
        }
        done
    }

    /// Whether Rasterize Effects applies: a drawing layer (not a row) holding an effect, in a row of
    /// drawings that isn't a sound row.
    pub fn can_rasterize_effects(&self) -> bool {
        let Some(row) = self.clip().and_then(|c| c.layers.get(self.layer)) else { return false };
        let i = self.selected_drawing_layer();
        row.holds_drawings()
            && !row.sound
            && self.current_drawing().and_then(|d| d.layers.get(i)).is_some_and(|l| !l.effects.is_empty())
    }

    /// Rasterize only the selected effect; every other effect remains live and editable.
    pub fn rasterize_selected_effect(&mut self) -> bool {
        let Some(selected) = self.effect_pick else { return false };
        if !self.can_rasterize_effects() || self.refuse_row_edit() {
            return false;
        }
        let target_id = self.current_drawing()
            .and_then(|d| d.layers.get(self.selected_drawing_layer()))
            .map(|l| l.id);
        let Some(target_id) = target_id else { return false };
        if !self.current_drawing()
            .and_then(|d| d.layers.iter().find(|l| l.id == target_id))
            .is_some_and(|l| l.effects.iter().any(|fx| fx.id == selected)) {
            return false;
        }
        let (local, fps, size) = (self.frame_in_drawing(), self.fps(), self.canvas_size());
        let cap = Some(tooncraft_engine::effects::render::cap(self.effect_quality));
        let mut next_selection = None;
        let done = self.step(Step::EffectsRasterized, |e| {
            let Some(d) = e.current_drawing() else { return false };
            // Resolve by the selected layer's stable id inside the undo transaction. Only this
            // layer (or this group's own descendants) is rendered and replaced; siblings above
            // and below it are never part of the rasterized range.
            let Some(index) = d.layers.iter().position(|l| l.id == target_id) else { return false };
            let Some(layer) = d.layers.get(index) else { return false };
            let Some(effect_index) = layer.effects.iter().position(|fx| fx.id == selected) else {
                return false;
            };
            let end = if layer.is_group() { block_end(&d.layers, index) } else { index + 1 };
            let Some(mut run) = d.layers.get(index..end).map(<[_]>::to_vec) else { return false };
            let Some(like) = run.first().cloned() else { return false };
            let Some(selected_effect) = like.effects.get(effect_index).cloned() else { return false };
            let remaining: Vec<_> = like.effects.iter().filter(|fx| fx.id != selected).cloned().collect();
            if let Some(root) = run.first_mut() {
                root.effects.clear();
                root.effects.push(selected_effect);
            }
            for child in run.iter_mut().skip(1) {
                child.effects.clear();
            }
            let pixels = tooncraft_engine::flatten::layers_picture(&run, &e.project.file, local, fps, size, cap);
            let mut made = super::flatten::made_like(&mut e.project, &like, None, pixels);
            made.effects = remaining.clone();
            // Removing the picked effect leaves its neighbours editable but does not
            // silently select a different effect.
            next_selection = None;
            let Some(d) = e.current_drawing_mut() else { return false };
            d.layers.splice(index..end, [made]);
            d.settle_groups();
            e.drawing_layer = index;
            e.clear_secondary_in_step()
        });
        if done {
            self.set_effect_pick(next_selection);
        }
        done
    }

    /// Rasterize Effects on the selected drawing layer: it (a group with what is in it) drawn with
    /// its shown effects at the current frame, where it shows in its group, into a new pixel layer
    /// standing for it, every effect gone; selected. A locked or hidden row asks first. One undo
    /// step.
    pub fn rasterize_effects(&mut self) -> bool {
        if !self.can_rasterize_effects() || self.refuse_row_edit() {
            return false;
        }
        let index = self.selected_drawing_layer();
        let (local, fps, size) = (self.frame_in_drawing(), self.fps(), self.canvas_size());
        let cap = Some(tooncraft_engine::effects::render::cap(self.effect_quality));
        let done = self.step(Step::EffectsRasterized, |e| {
            let Some(d) = e.current_drawing() else { return false };
            let end = block_end(&d.layers, index);
            let Some(run) = d.layers.get(index..end).map(<[_]>::to_vec) else { return false };
            let Some(like) = run.first().cloned() else { return false };
            let pixels = tooncraft_engine::flatten::layers_picture(&run, &e.project.file, local, fps, size, cap);
            let made = super::flatten::made_like(&mut e.project, &like, None, pixels);
            let Some(d) = e.current_drawing_mut() else { return false };
            d.layers.splice(index..end, [made]);
            d.settle_groups();
            e.drawing_layer = index;
            e.clear_secondary_in_step()
        });
        if done {
            self.set_effect_pick(None);
        }
        done
    }
}

#[cfg(test)]
mod tests;
