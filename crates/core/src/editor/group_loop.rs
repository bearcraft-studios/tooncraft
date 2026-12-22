//! Groups of rows in time: their cell in the timeline (selected, retimed by its grips, its menu),
//! the loop that repeats what is in them, and Loop Drawings, which makes one.

use crate::editor::Step;
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::groups::{self, Group};
use tooncraft_engine::moves::{group_span, retime_group_start};
use tooncraft_engine::playback::LoopMode;
use tooncraft_engine::project::{AnimationLayer, Id};
use tooncraft_engine::transform::Transform;

use super::Editor;
use super::groups::GROUP_NAME;
use super::reorder::LayerList;

/// What Loop Drawings takes: the selected drawings (with rows) and the selected groups of rows'
/// cells, their frames from `start` to `end`, and the rows they are on (the groups' own), top
/// first, leaving out those inside a selected group.
#[derive(Clone, Debug, PartialEq)]
struct LoopPlan {
    drawings: Vec<Id>,
    rows: Vec<Id>,
    start: u32,
    end: u32,
}

impl Editor {
    /// The selected row's cell when it is a group of rows and the current frame is on its cell
    /// (the group's id): the group cell is then the selected one.
    pub(crate) fn selected_group_cell(&self) -> Option<Id> {
        let clip = self.clip()?;
        let row = clip.layers.get(self.layer).filter(|r| r.is_group())?;
        let (start, end) = group_span(clip, row);
        (start..=end).contains(&self.frame).then_some(row.id)
    }

    /// How the selected group of rows repeats what is in it (none inside: it doesn't); none when
    /// the selected row isn't a group of rows.
    pub fn group_loop_mode(&self) -> Option<Option<LoopMode>> {
        self.clip()?.layers.get(self.layer)?.group.map(|g| g.looping)
    }

    /// Sets how the selected group of rows repeats what is in it. One undo step (none when it
    /// doesn't change).
    pub fn set_group_loop_mode(&mut self, mode: Option<LoopMode>) -> bool {
        if self.group_loop_mode().is_none_or(|m| m == mode) {
            return false;
        }
        self.step(Step::LoopMode, |e| {
            let at = e.layer;
            let Some(g) = e.clip_mut().and_then(|c| c.layers.get_mut(at)).and_then(|r| r.group.as_mut()) else {
                return false;
            };
            g.looping = mode;
            true
        })
    }

    /// Starts retiming the selected group of rows' cell by its end grip (`end`) or its start grip;
    /// a locked or hidden group asks to be unlocked (or shown) first.
    pub(super) fn retime_group_begin(&mut self, end: bool) -> bool {
        let Some(group) = self.selected_group_cell() else { return false };
        if self.refuse_row_edit() {
            return false;
        }
        let before = self.snapshot();
        self.retime = Some(super::Retime { before, drawings: Vec::new(), group: Some(group), end, frames: 0 });
        true
    }

    /// Group of rows `id`'s grip dragged `frames` frames from where it was (the project as it was
    /// before the drag): the end grip sets its last frame (never before its first); the start grip
    /// moves its first frame (from 1, never past its last) and everything in it as far, its last
    /// frame staying.
    pub(super) fn retime_group_to(&mut self, id: Id, end: bool, frames: i32) {
        let Some(clip) = self.clip_mut() else { return };
        let Some(g) = clip.layers.iter().position(|r| r.id == id) else { return };
        let length = clip.length();
        let Some((first, last)) = clip.layers.get(g).map(|r| group_span(clip, r)) else { return };
        let moved = |f: u32| (i64::from(f) + i64::from(frames)).clamp(1, i64::from(u32::MAX)) as u32;
        if end {
            if let Some(group) = clip.layers.get_mut(g).and_then(|r| r.group.as_mut()) {
                group.end = Some(moved(last).max(first));
            }
            return;
        }
        let block = groups::block_end(&clip.layers, g);
        let Some(rows) = clip.layers.get_mut(g..block) else { return };
        retime_group_start(rows, moved(first).min(last), false, length);
    }

    /// The group of rows' cell the drawing menu was opened on (its row), if it was.
    pub(super) fn menu_group(&self) -> Option<usize> {
        let (row, id) = self.grid.menu?;
        self.clip()?.layers.get(row).filter(|r| r.id == id && r.is_group()).map(|_| row)
    }

    /// The menu of group of rows `g`'s cell: [Copy] (no drawing selected), Select Multiple, [Extend
    /// to End] | [Loop Drawings] | Clear, Delete.
    pub(super) fn group_cell_menu(&self, g: usize) -> Vec<Vec<crate::DrawingAction>> {
        use crate::DrawingAction as A;
        let mut first = Vec::new();
        if self.chosen_drawings().is_empty() {
            first.push(A::Copy);
        }
        first.push(A::SelectMultiple);
        if self.can_extend_to_end(g) {
            first.push(A::ExtendToEnd);
        }
        let second = if self.can_loop_drawings() { vec![A::LoopDrawings] } else { Vec::new() };
        let mut groups = vec![first, second, vec![A::Clear, A::Delete]];
        groups.retain(|g| !g.is_empty());
        groups
    }

    /// Whether group of rows `g`'s cell offers Extend to End: it has a last frame of its own, before
    /// the scene's end or before what is in it ends.
    fn can_extend_to_end(&self, g: usize) -> bool {
        let Some(clip) = self.clip() else { return false };
        let end = clip.layers.get(g).and_then(|r| r.group).and_then(|gr| gr.end);
        end.is_some_and(|e| e < clip.length() || e < clip.group_content_end(g))
    }

    /// Extend to End: group of rows `g` runs to the scene's end (its last frame let go). One undo
    /// step.
    pub(super) fn extend_to_end(&mut self, g: usize) -> bool {
        if !self.can_extend_to_end(g) {
            return false;
        }
        self.step(Step::ExtendedToEnd, |e| {
            let Some(group) = e.clip_mut().and_then(|c| c.layers.get_mut(g)).and_then(|r| r.group.as_mut()) else {
                return false;
            };
            group.end = None;
            true
        })
    }

    /// The group cell menu's Copy: group of rows `g` with what is in it, alone, for Paste. No undo
    /// step.
    pub(super) fn copy_group_cell(&mut self, g: usize) -> bool {
        self.end_stroke();
        self.drop_lift();
        let rows = self.clip().map(|c| super::clipboard::blocks_of(&c.layers, &[g])).unwrap_or_default();
        if rows.is_empty() {
            return false;
        }
        let links = self.row_links(&rows);
        self.put_on_clipboard(super::clipboard::Copied::Rows(rows));
        self.clipboard_links = links;
        self.changed();
        true
    }

    /// Every drawing of the rows inside the selected groups of rows (what their Clear empties).
    pub(super) fn drawings_in_chosen_groups(&self) -> Vec<Id> {
        let Some(clip) = self.clip() else { return Vec::new() };
        let mut out = Vec::new();
        for id in self.chosen_group_cells() {
            let Some(g) = clip.layers.iter().position(|r| r.id == id) else { continue };
            let inside = clip.layers.get(g + 1..groups::block_end(&clip.layers, g)).unwrap_or_default();
            out.extend(inside.iter().flat_map(|r| r.drawings.iter().map(|d| d.id)));
        }
        out
    }

    /// The selected groups of rows' cells: the selected row's and those of the rows selected
    /// beside it that are groups of rows.
    fn chosen_group_cells(&self) -> Vec<Id> {
        let Some(clip) = self.clip() else { return Vec::new() };
        let primary = clip.layers.get(self.layer).map(|r| r.id);
        primary
            .into_iter()
            .chain(self.secondary_rows.iter().copied())
            .filter(|id| clip.layers.iter().any(|r| r.id == *id && r.is_group()))
            .collect()
    }

    /// What Loop Drawings would take; none when fewer than two drawings and groups' cells are
    /// selected.
    fn loop_plan(&self) -> Option<LoopPlan> {
        let clip = self.clip()?;
        let drawings: Vec<(usize, Id)> =
            self.chosen_drawings().into_iter().filter_map(|d| Some((self.row_of_drawing(d)?, d))).collect();
        let cells: Vec<usize> = self
            .chosen_group_cells()
            .into_iter()
            .filter_map(|id| clip.layers.iter().position(|r| r.id == id))
            .collect();
        if drawings.len() + cells.len() < 2 {
            return None;
        }
        let mut spans: Vec<(u32, u32)> = Vec::new();
        for &(row, id) in &drawings {
            let r = clip.layers.get(row)?;
            let d = r.drawings.get(r.drawing_index(id)?)?;
            spans.push((d.start, d.end()));
        }
        for &g in &cells {
            spans.push(group_span(clip, clip.layers.get(g)?));
        }
        let start = spans.iter().map(|s| s.0).min()?;
        let end = spans.iter().map(|s| s.1).max()?;
        let inside_chosen = |i: usize| groups::ancestors(&clip.layers, i).into_iter().any(|g| cells.contains(&g));
        let mut rows: Vec<usize> = drawings.iter().map(|d| d.0).chain(cells.iter().copied()).collect();
        rows.sort_unstable();
        rows.dedup();
        rows.retain(|&i| !inside_chosen(i));
        let rows = rows.into_iter().filter_map(|i| clip.layers.get(i).map(|r| r.id)).collect();
        Some(LoopPlan { drawings: drawings.into_iter().map(|d| d.1).collect(), rows, start, end })
    }

    /// Whether the drawing menu offers Loop Drawings: two or more drawings and groups of rows'
    /// cells are selected.
    pub(crate) fn can_loop_drawings(&self) -> bool {
        self.loop_plan().is_some()
    }

    /// Loop Drawings: a new group of rows, right above the topmost row taken, gathers the selected
    /// drawings and groups of rows' cells and repeats them round and round once more after their
    /// end (its frames from their first to their end plus their length again). A row whose drawings
    /// are all selected, and a group, goes into it whole; a row with only some selected leaves them
    /// to a copy of itself (without its other drawings) that goes in instead. The group is selected.
    /// One undo step.
    pub fn loop_drawings(&mut self) -> bool {
        let Some(plan) = self.loop_plan() else { return false };
        self.step(Step::DrawingsLooped, |e| e.loop_in_step(&plan))
    }

    fn loop_in_step(&mut self, plan: &LoopPlan) -> bool {
        let (w, h) = self.canvas_size();
        let mut group = self.project.new_row_group(GROUP_NAME);
        group.transform = Transform::still_at(Vec2::new(w as f32 / 2.0, h as f32 / 2.0));
        let repeat = plan.end.saturating_sub(plan.start).saturating_add(1);
        group.group = Some(Group {
            start: Some(plan.start),
            end: Some(plan.end.saturating_add(repeat)),
            looping: Some(LoopMode::Normal),
            ..Group::default()
        });
        let gid = group.id;
        let Some(clip) = self.clip() else { return false };
        let Some(top) = plan.rows.iter().filter_map(|id| clip.layers.iter().position(|r| r.id == *id)).min() else {
            return false;
        };
        group.depth = clip.layers.get(top).map_or(0, |r| r.depth);
        // the rows going in: whole, or a copy holding only the selected drawings
        let mut going = Vec::with_capacity(plan.rows.len());
        let mut copied: Vec<(Id, Id)> = Vec::new();
        for &id in &plan.rows {
            let copy_id = self.project.new_id();
            let Some(clip) = self.clip_mut() else { return false };
            let Some(at) = clip.layers.iter().position(|r| r.id == id) else { continue };
            let Some(row) = clip.layers.get_mut(at) else { continue };
            let drawings = std::mem::take(&mut row.drawings);
            if row.is_group() || drawings.iter().all(|d| plan.drawings.contains(&d.id)) {
                row.drawings = drawings;
                going.push(id);
                continue;
            }
            let (taken, kept): (Vec<_>, Vec<_>) = drawings.into_iter().partition(|d| plan.drawings.contains(&d.id));
            // a copy of the row (one fill reference a scene: not one) holding the selected drawings
            let mut copy = AnimationLayer { id: copy_id, drawings: taken, fill_reference: false, ..row.clone() };
            row.drawings = kept;
            self.project.renew_effects(&mut copy.effects);
            going.push(copy_id);
            copied.push((id, copy_id));
            let Some(clip) = self.clip_mut() else { return false };
            clip.layers.insert(at, copy);
        }
        let Some(clip) = self.clip_mut() else { return false };
        // a copy follows in the transform hierarchy what its row follows
        super::link_duplicates(clip, &copied);
        let top = plan
            .rows
            .iter()
            .chain(&going)
            .filter_map(|id| clip.layers.iter().position(|r| r.id == *id))
            .min()
            .unwrap_or(top);
        clip.layers.insert(top.min(clip.layers.len()), group);
        self.layer = top;
        self.drawing_layer = 0;
        self.gather_in_step(LayerList::Rows, gid, &going);
        self.clear_secondary_in_step()
    }
}

#[cfg(test)]
mod tests {
    use tooncraft_engine::groups::Group;
    use tooncraft_engine::layered::Layered;
    use tooncraft_engine::playback::LoopMode;
    use tooncraft_engine::project::Project;

    use super::*;

    /// An editor over rows with drawings at the spans given (start, length), each painted.
    pub(super) fn editor(spans: &[&[(u32, u32)]]) -> Editor {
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

    /// Makes row `g` a group of rows holding the `n` rows under it.
    pub(super) fn group_rows(e: &mut Editor, g: usize, n: usize, group: Group) {
        let clip = e.clip_mut().unwrap();
        clip.layers[g].group = Some(group);
        clip.layers[g].drawings.clear();
        for r in &mut clip.layers[g + 1..=g + n] {
            r.depth += 1;
        }
        clip.settle_groups();
    }

    /// The ids of the layers the canvas shows at the current frame, bottom first.
    fn shown(e: &mut Editor) -> Vec<u64> {
        e.render_frame().layers.iter().flat_map(Layered::leaves).map(|l| l.id).collect()
    }

    #[test]
    fn the_canvas_shows_a_looping_groups_content_again_past_its_end() {
        // G (to frame 7, looping) holding R2 A[1] B[2-3]; R3 C[1-9] under it
        let mut e = editor(&[&[], &[(1, 1), (2, 2)], &[(1, 9)]]);
        group_rows(&mut e, 0, 1, Group { end: Some(7), looping: Some(LoopMode::Normal), ..Group::default() });
        let clip = e.clip().unwrap();
        let a = clip.layers[1].drawings[0].layers[0].id;
        let b = clip.layers[1].drawings[1].layers[0].id;
        let c = clip.layers[2].drawings[0].layers[0].id;
        let mut at = |f: u32| {
            e.go_to_frame(f);
            shown(&mut e)
        };
        assert_eq!(at(1), vec![c, a]);
        assert_eq!(at(4), vec![c, a]);
        assert_eq!(at(6), vec![c, b]);
        assert_eq!(at(7), vec![c, a]);
        // past the group's last frame only the row under it
        assert_eq!(at(8), vec![c]);
    }

    fn names(e: &Editor) -> Vec<String> {
        e.clip().unwrap().layers.iter().map(|r| r.name.clone()).collect()
    }

    fn depths(e: &Editor) -> Vec<usize> {
        e.clip().unwrap().layers.iter().map(|r| r.depth).collect()
    }

    fn spans(e: &Editor) -> Vec<Vec<(u32, u32)>> {
        e.clip().unwrap().layers.iter().map(|r| r.drawings.iter().map(|d| (d.start, d.length)).collect()).collect()
    }

    #[test]
    fn loop_drawings_gathers_the_selected_drawings_in_a_new_looping_group() {
        // R1 A[1] B[2-3]; R2 C[1] D[2] E[5]; B and C and D selected (B the current drawing)
        let mut e = editor(&[&[(1, 1), (2, 2)], &[(1, 1), (2, 1), (5, 1)]]);
        e.go_to_frame(2);
        let clip = e.clip().unwrap();
        let ids: Vec<Vec<Id>> = clip.layers.iter().map(|r| r.drawings.iter().map(|d| d.id).collect()).collect();
        e.secondary_drawings = vec![ids[1][0], ids[1][1]];
        assert!(e.drawing_menu().iter().flatten().any(|a| *a == crate::DrawingAction::LoopDrawings));
        let steps = e.can_undo();
        assert!(e.loop_drawings());
        // the group right above R1, a copy of R1 with B, a copy of R2 with C and D; A and E stay
        assert_eq!(names(&e), ["Group", "R1", "R2", "R1", "R2"]);
        assert_eq!(depths(&e), [0, 1, 1, 0, 0]);
        assert_eq!(spans(&e), vec![vec![], vec![(2, 2)], vec![(1, 1), (2, 1)], vec![(1, 1)], vec![(5, 1)]]);
        let g = e.clip().unwrap().layers[0].group.unwrap();
        // its frames 1 to 3, then once again: to 6, round and round
        assert_eq!((g.start, g.end, g.looping), (Some(1), Some(6), Some(LoopMode::Normal)));
        assert_eq!(e.selected_layer(), 0);
        assert!(e.secondary_drawings.is_empty());
        assert!(e.can_undo() != steps);
        // frame 5 shows the group's frame 2 (B and D) over E's row
        assert_eq!(e.clip().unwrap().row_frames(5)[1], Some(2));
        assert!(e.undo());
        assert_eq!(names(&e), ["R1", "R2"]);
    }

    #[test]
    fn loop_drawings_takes_rows_whole_and_needs_two_things() {
        // R1 A[1-2]; R2 B[3]: A alone offers no loop; A and B take both rows whole
        let mut e = editor(&[&[(1, 2)], &[(3, 1)]]);
        assert!(!e.can_loop_drawings());
        let b = e.clip().unwrap().layers[1].drawings[0].id;
        e.secondary_drawings = vec![b];
        assert!(e.loop_drawings());
        assert_eq!(names(&e), ["Group", "R1", "R2"]);
        assert_eq!(depths(&e), [0, 1, 1]);
        let g = e.clip().unwrap().layers[0].group.unwrap();
        assert_eq!((g.start, g.end), (Some(1), Some(6)));
        // the scene runs to the group's end
        assert_eq!(e.clip().unwrap().length(), 6);
    }

    #[test]
    fn a_selected_group_cells_grips_retime_its_frames_as_one_step() {
        // G (frames 1 to 6) holding R2 A[2-3]
        let mut e = editor(&[&[], &[(2, 2)]]);
        group_rows(&mut e, 0, 1, Group { end: Some(6), ..Group::default() });
        e.select_layer(0);
        e.go_to_frame(3);
        let g = e.clip().unwrap().layers[0].id;
        assert_eq!(e.selected_group_cell(), Some(g));
        assert!(e.timeline().rows[0].group_selected);
        let span = |e: &Editor| e.clip().unwrap().layers[0].group.map(|g| (g.start, g.end)).unwrap();
        let steps = e.can_undo();
        // the end grip: two frames later, then back past the start (held at its first frame)
        assert!(e.retime_drawing_begin(g, true));
        e.retime_to(2);
        assert_eq!(span(&e), (None, Some(8)));
        e.retime_to(-9);
        assert_eq!(span(&e), (None, Some(1)));
        e.retime_to(3);
        e.retime_end();
        assert_eq!(span(&e), (None, Some(9)));
        assert!(e.can_undo() != steps);
        // the start grip: two frames later, what is in it along
        assert!(e.retime_drawing_begin(g, false));
        e.retime_to(2);
        e.retime_end();
        assert_eq!(span(&e), (Some(3), Some(9)));
        assert_eq!(spans(&e)[1], vec![(4, 2)]);
        assert!(e.undo());
        assert_eq!(span(&e), (None, Some(9)));
        // off the group's cell its grips don't take
        e.go_to_frame(12);
        assert_eq!(e.selected_group_cell(), None);
        assert!(!e.retime_drawing_begin(g, true));
    }

    /// A tap on the grid on row place `row` (its top among the shown rows), frame `frame`.
    fn tap(e: &mut Editor, row: usize, frame: u32) -> Option<crate::editor::grid::DrawingMenuAt> {
        let fw = crate::chrome::FRAME_WIDTH;
        let at =
            Vec2::new(crate::chrome::frame_x(frame, fw, 0.0) + 10.0, row as f32 * crate::chrome::TIMELINE_ROW + 10.0);
        e.grid_tap(at, fw)
    }

    #[test]
    fn a_second_tap_on_a_group_cell_opens_its_menu() {
        use crate::DrawingAction as A;
        // G (frames 1 to 4) holding R2 A[1-2]; R3 B[1-8]
        let mut e = editor(&[&[], &[(1, 2)], &[(1, 8)]]);
        group_rows(&mut e, 0, 1, Group { end: Some(4), ..Group::default() });
        // the first tap selects the group on frame 3; the second opens the menu there
        assert!(tap(&mut e, 0, 3).is_none());
        assert_eq!((e.selected_layer(), e.frame()), (0, 3));
        let at = tap(&mut e, 0, 3).unwrap();
        assert_eq!(at.frame, 3);
        // its last frame before the scene's end: Extend to End
        assert_eq!(e.drawing_menu(), vec![vec![A::Copy, A::SelectMultiple, A::ExtendToEnd], vec![A::Clear, A::Delete]]);
        assert!(e.drawing_action(A::ExtendToEnd));
        assert_eq!(e.clip().unwrap().layers[0].group.unwrap().end, None);
        assert!(tap(&mut e, 0, 3).is_some());
        assert_eq!(e.drawing_menu(), vec![vec![A::Copy, A::SelectMultiple], vec![A::Clear, A::Delete]]);
        // Copy takes the group with what is in it, alone
        assert!(e.drawing_action(A::Copy));
        assert!(e.can_paste_rows());
        // Clear empties every drawing inside, rows and drawings staying
        assert!(tap(&mut e, 0, 3).is_some());
        assert!(e.drawing_action(A::Clear));
        let clip = e.clip().unwrap();
        assert!(clip.layers[1].drawings[0].is_clear());
        assert!(!clip.layers[2].drawings[0].is_clear());
        // Delete takes the group and what is in it
        assert!(tap(&mut e, 0, 3).is_some());
        assert!(e.drawing_action(A::Delete));
        assert_eq!(names(&e), ["R3"]);
    }

    #[test]
    fn the_loop_mode_list_sets_how_a_group_repeats() {
        let s = crate::Session::with_canvas(16, 16, 24);
        assert!(s.loop_picker().is_none());
        s.add_row_group();
        let picker = s.loop_picker().unwrap();
        assert_eq!((picker.label.as_str(), picker.chosen), ("Don't Loop", Some(0)));
        assert_eq!(picker.groups[0].title.as_deref(), Some("LOOP MODES"));
        assert_eq!(picker.groups[0].items, ["Don't Loop", "Normal", "Boomerang"]);
        assert!(s.choose_loop(2));
        assert_eq!(s.loop_picker().unwrap().label, "Boomerang");
        assert!(!s.choose_loop(2));
        assert!(s.undo());
        assert_eq!(s.loop_picker().unwrap().chosen, Some(0));
    }

    #[test]
    fn the_start_grip_takes_keys_along_and_a_locked_group_asks_first() {
        use tooncraft_engine::easing::{EaseKind, Easing};
        use tooncraft_engine::keyframes::{FLOAT, KeyValue, OPACITY};
        // G (frames 2 to 9, an opacity key on its frame 3) holding R2 A[2-3]
        let mut e = editor(&[&[], &[(2, 2)]]);
        group_rows(&mut e, 0, 1, Group { start: Some(2), end: Some(9), ..Group::default() });
        let ease = Easing::new(EaseKind::Linear);
        let key = e.clip_mut().unwrap().layers[0].keyframes.channel_mut(OPACITY, FLOAT).unwrap();
        key.set(2, KeyValue::Float(0.5), &ease);
        e.select_layer(0);
        e.go_to_frame(2);
        let g = e.clip().unwrap().layers[0].id;
        assert!(e.retime_drawing_begin(g, false));
        e.retime_to(3);
        e.retime_end();
        let clip = e.clip().unwrap();
        assert_eq!(clip.layers[0].group.map(|g| (g.start, g.end)), Some((Some(5), Some(9))));
        assert_eq!(clip.layers[0].keyframes.channel(OPACITY).unwrap().keys[0].frame, 5);
        assert_eq!(spans(&e)[1], vec![(5, 2)]);
        // never past its last frame
        e.go_to_frame(5);
        assert!(e.retime_drawing_begin(g, false));
        e.retime_to(20);
        e.retime_end();
        assert_eq!(e.clip().unwrap().layers[0].group.map(|g| (g.start, g.end)), Some((Some(9), Some(9))));
        // locked: the alert, nothing retimed
        assert!(e.undo());
        assert!(e.set_layer_locked(0, true));
        e.go_to_frame(5);
        assert!(!e.retime_drawing_begin(g, true));
        assert!(e.locked_prompt().is_some());
    }
}
