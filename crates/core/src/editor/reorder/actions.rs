//! The actions a row swiped to the left uncovers on its right: Duplicate and Delete for a row of
//! the timeline, Lock (or Unlock), Duplicate and Delete for a layer of the Layers panel, Rename,
//! Duplicate and Delete for a scene of the scenes popover, Delete for an effect of the Properties
//! panel's Effects card. Each acts on the swiped row alone. Let go past
//! [`super::SWIPE_STRIP`], the actions come out to their full width and stay; a tap on one runs it
//! and the row slides back. While its actions show, the row itself takes no other press: one on it
//! (beside its actions) only sends it back. In the Layers panel and the scenes popover one row
//! shows its actions at a time, a press anywhere else in a list only sending it back; the
//! timeline's rows stay out together, through presses elsewhere (another row picked, a tool, the
//! canvas, the frames), until one is pressed, swiped back to the right or one of its actions is
//! tapped.

use tooncraft_engine::project::Id;

use super::{Editor, LayerList, PAPER, SWIPE_BACK_SECONDS, SWIPE_BUTTON, SWIPE_REVEAL_SECONDS, ease_out, progress};
use crate::chrome;
use crate::editor::lock_check::Action;

/// The red of an action that deletes.
pub const DESTRUCTIVE: u32 = 0xFF6161;
/// How strongly the foreground shows behind Lock and Rename.
pub const QUIET_ALPHA: f32 = 0.3;
/// The actions' titles' size (semibold).
pub const TITLE_SIZE: f32 = 12.0;

/// One of the actions uncovered: its title and the colour behind it (at `alpha`), the title white.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SwipeButton {
    pub title: String,
    pub colour: u32,
    pub alpha: f32,
}

/// A row whose actions show: where it is in its list as it shows, how far left it shows (below
/// 0), and its actions laid left to right across the strip it uncovers (each [`SWIPE_BUTTON`] wide
/// at full width, narrower in proportion while coming out or going back).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SwipeView {
    pub list: LayerList,
    pub index: u32,
    pub offset: f32,
    pub buttons: Vec<SwipeButton>,
    /// Still coming out or going back: draw again next frame.
    pub animating: bool,
}

/// What an action leaves to the interface.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum SwipeOutcome {
    /// A scene's Rename: its name edited in place, then [`Editor::rename_scene`].
    RenameScene { index: u32 },
}

/// The row whose actions show (or are going back): its offset going from `from` to `to` since
/// `since`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Reveal {
    list: LayerList,
    id: Id,
    from: f32,
    to: f32,
    since: f64,
}

impl Reveal {
    fn offset(&self, now: f64) -> f32 {
        let t = progress(now, self.since, self.seconds());
        self.from + (self.to - self.from) * ease_out(t)
    }

    fn seconds(&self) -> f64 {
        if self.to == 0.0 { SWIPE_BACK_SECONDS } else { SWIPE_REVEAL_SECONDS }
    }

    fn open(&self) -> bool {
        self.to < 0.0
    }
}

/// What an action does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Lock(bool),
    Rename,
    Duplicate,
    Delete,
}

impl Editor {
    /// The actions entry `id` of `list` uncovers when swiped to the left, in order.
    fn swipe_acts(&self, list: LayerList, id: Id) -> Vec<Act> {
        let locked = match list {
            // a timeline row has no Lock among them (its menu locks it)
            LayerList::Rows if id != PAPER => {
                return if self.clip().is_some_and(|c| c.layers.iter().any(|r| r.id == id)) {
                    vec![Act::Duplicate, Act::Delete]
                } else {
                    Vec::new()
                };
            }
            LayerList::DrawingLayers => {
                self.current_drawing().and_then(|d| d.layers.iter().find(|l| l.id == id)).map(|l| l.locked)
            }
            LayerList::Scenes => {
                return if self.project.scenes.iter().any(|c| c.id == id) {
                    vec![Act::Rename, Act::Duplicate, Act::Delete]
                } else {
                    Vec::new()
                };
            }
            // an effect: Delete alone
            LayerList::Effects | LayerList::RowEffects => {
                let there = self.nest_of(list).iter().any(|e| e.id == id);
                return if there { vec![Act::Delete] } else { Vec::new() };
            }
            _ => None,
        };
        locked.map_or_else(Vec::new, |locked| vec![Act::Lock(!locked), Act::Duplicate, Act::Delete])
    }

    /// The actions entry `id` of `list` uncovers, as they show.
    pub(crate) fn swipe_buttons(&self, list: LayerList, id: Id) -> Vec<SwipeButton> {
        let theme = chrome::theme_of(self.light_theme());
        self.swipe_acts(list, id)
            .into_iter()
            .map(|a| {
                let (title, colour, alpha) = match a {
                    Act::Lock(true) => ("Lock", theme.foreground, QUIET_ALPHA),
                    Act::Lock(false) => ("Unlock", theme.foreground, QUIET_ALPHA),
                    Act::Rename => ("Rename", theme.foreground, QUIET_ALPHA),
                    Act::Duplicate => ("Duplicate", theme.accent2, 1.0),
                    Act::Delete => ("Delete", DESTRUCTIVE, 1.0),
                };
                SwipeButton { title: title.to_owned(), colour, alpha }
            })
            .collect()
    }

    /// A swipe to the left let go at `offset`: the actions (reaching `reach`) come out in full;
    /// in a list that shows them one row at a time, any other row's go back.
    pub(super) fn reveal_actions(&mut self, list: LayerList, id: Id, offset: f32, reach: f32, now: f64) {
        if !Self::several_out(list) {
            self.close_swipes_of(now, |r| !Self::several_out(r.list));
        }
        self.reveals.retain(|r| (r.list, r.id) != (list, id));
        self.reveals.push(Reveal { list, id, from: offset, to: -reach, since: now });
        self.changed();
    }

    /// The rows whose actions show and `which` takes sent back (each from where it shows at `now`).
    fn close_swipes_of(&mut self, now: f64, which: impl Fn(&Reveal) -> bool) {
        let mut closed = false;
        for r in self.reveals.iter_mut().filter(|r| r.open() && which(r)) {
            *r = Reveal { from: r.offset(now), to: 0.0, since: now, ..*r };
            closed = true;
        }
        if closed {
            self.changed();
        }
    }

    /// The row of the Layers panel or the scenes popover whose actions show sent back (from where
    /// it shows at `now`); the timeline's stay out.
    pub fn close_swipe(&mut self, now: f64) {
        self.close_swipes_of(now, |r| !Self::several_out(r.list));
    }

    /// Row `id` of `list` swiped back to the right while its actions show: they go back. True when
    /// they showed.
    pub(super) fn swipe_back(&mut self, list: LayerList, id: Id, now: f64) -> bool {
        let open = self.reveals.iter().any(|r| r.open() && (r.list, r.id) == (list, id));
        if open {
            self.close_swipes_of(now, |r| (r.list, r.id) == (list, id));
        }
        open
    }

    /// A press on row `index` (as it shows) of `list` at `at` across, the list `width` wide, while
    /// rows' actions show: on one of the pressed row's actions it runs (that row alone) and the row
    /// slides back; elsewhere on that row it only slides back. A press on another row sends back
    /// a row of a list that shows them one at a time (the press taken by that alone), and leaves
    /// the timeline's rows out (the press going on as any). True when the press was taken so.
    pub(super) fn swipe_press(&mut self, list: LayerList, index: usize, at_x: f32, width: f32, now: f64) -> bool {
        let pressed = self.list_items(list).get(index).map(|i| i.id);
        let on = self.reveals.iter().copied().find(|r| r.open() && r.list == list && Some(r.id) == pressed);
        if let Some(r) = on {
            let acts = self.swipe_acts(r.list, r.id);
            let reach = acts.len() as f32 * SWIPE_BUTTON;
            let left = width - reach;
            self.close_swipes_of(now, |o| (o.list, o.id) == (r.list, r.id));
            if at_x >= left && at_x <= width {
                let k = ((at_x - left) / SWIPE_BUTTON) as usize;
                if let Some(a) = acts.get(k.min(acts.len().saturating_sub(1))) {
                    self.run_swipe(r.list, r.id, *a);
                }
            }
            return true;
        }
        if self.reveals.iter().any(|r| r.open() && !Self::several_out(r.list)) {
            self.close_swipes_of(now, |r| !Self::several_out(r.list));
            return true;
        }
        false
    }

    /// Whether `list`'s rows keep their actions out together and through presses elsewhere (the
    /// timeline's); in the other lists one row shows them at a time.
    fn several_out(list: LayerList) -> bool {
        list == LayerList::Rows
    }

    /// Runs action `a` on entry `id` of `list`.
    fn run_swipe(&mut self, list: LayerList, id: Id, a: Act) {
        let Some(i) = self.nest_of(list).iter().position(|e| e.id == id) else { return };
        if a == Act::Delete && self.refuse_action(Action::Delete { list, index: i, alone: true }) {
            return;
        }
        match (list, a) {
            (LayerList::Rows, Act::Duplicate) => {
                self.duplicate_layer(i);
            }
            (LayerList::Rows, Act::Delete) => {
                self.delete_layer(i);
            }
            (LayerList::DrawingLayers, Act::Lock(on)) => {
                self.set_drawing_layer_locked(i, on);
            }
            (LayerList::DrawingLayers, Act::Duplicate) => {
                self.duplicate_drawing_layer(i);
            }
            (LayerList::DrawingLayers, Act::Delete) => {
                self.delete_panel_layer(i, false);
            }
            (LayerList::Scenes, Act::Rename) => {
                self.swipe_outcome = Some(SwipeOutcome::RenameScene { index: i as u32 })
            }
            (LayerList::Scenes, Act::Duplicate) => {
                self.duplicate_scene(i);
            }
            (LayerList::Scenes, Act::Delete) => {
                self.delete_scene(i);
            }
            (LayerList::Effects | LayerList::RowEffects, Act::Delete) => {
                self.delete_effect(list == LayerList::RowEffects, id);
            }
            _ => {}
        }
        self.changed();
    }

    /// What the last action left to the interface, once.
    pub fn take_swipe_outcome(&mut self) -> Option<SwipeOutcome> {
        self.swipe_outcome.take()
    }

    /// The rows whose actions show (or are going back) at `now`, those that are back (or gone)
    /// forgotten.
    pub fn swipe_views(&mut self, now: f64) -> Vec<SwipeView> {
        let reveals = std::mem::take(&mut self.reveals);
        let mut views = Vec::with_capacity(reveals.len());
        for r in reveals {
            let index = self.list_items(r.list).iter().position(|i| i.id == r.id);
            let t = progress(now, r.since, r.seconds());
            let (Some(index), false) = (index, !r.open() && t >= 1.0) else { continue };
            views.push(SwipeView {
                list: r.list,
                index: index as u32,
                offset: r.offset(now),
                buttons: self.swipe_buttons(r.list, r.id),
                animating: t < 1.0,
            });
            self.reveals.push(r);
        }
        views
    }

    /// The first row whose actions show (or are going back) at `now` (see [`Self::swipe_views`]).
    pub fn swipe_view(&mut self, now: f64) -> Option<SwipeView> {
        self.swipe_views(now).into_iter().next()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tooncraft_engine::geom::Vec2;
    use tooncraft_engine::project::Project;

    fn editor() -> Editor {
        let mut p = Project::new("x", 16, 16, 24);
        let row = p.new_animation_layer("Layer 2");
        p.scenes[0].layers.insert(0, row);
        Editor::new(p)
    }

    fn rows(e: &Editor) -> Vec<String> {
        e.clip().map(|c| c.layers.iter().map(|r| r.name.clone()).collect()).unwrap_or_default()
    }

    /// Swipes row `index` of `list` (300 wide) left by `dx` and lets go at `t`.
    fn swipe_left(e: &mut Editor, list: LayerList, index: usize, dx: f32, t: f64) {
        assert!(e.list_press(list, index, Vec2::new(250.0, 10.0), 300.0, 400.0, t));
        for k in 1..=4 {
            e.list_move(Vec2::new(250.0 - dx * k as f32 / 4.0, 10.0), t + 0.01 * k as f64);
        }
        e.list_release(t + 0.05);
    }

    #[test]
    fn a_row_swiped_left_uncovers_duplicate_and_delete_and_runs_the_one_tapped() {
        let mut e = editor();
        // the row follows the pointer left as far as its actions reach, dragging behind past them
        assert!(e.list_press(LayerList::Rows, 1, Vec2::new(250.0, 10.0), 300.0, 400.0, 0.0));
        e.list_move(Vec2::new(200.0, 10.0), 0.01);
        assert_eq!(e.list_drag(0.01).map(|v| v.swipe), Some(-50.0));
        e.list_move(Vec2::new(0.0, 10.0), 0.02);
        let far = e.list_drag(0.02).map_or(0.0, |v| v.swipe);
        assert!(far < -2.0 * SWIPE_BUTTON && far > -250.0, "{far}");
        e.list_release(0.03);
        // let go, the two actions stay out in full (a timeline row has no Lock among them)
        let v = e.swipe_view(1.0);
        let titles = v.as_ref().map(|v| v.buttons.iter().map(|b| b.title.clone()).collect::<Vec<_>>());
        assert_eq!(titles, Some(vec!["Duplicate".to_owned(), "Delete".to_owned()]));
        assert_eq!(v.as_ref().map(|v| (v.index, v.offset, v.animating)), Some((1, -2.0 * SWIPE_BUTTON, false)));
        assert_eq!(v.map(|v| v.buttons[1].colour), Some(DESTRUCTIVE));
        // a press on Duplicate runs it on the swiped row alone, and the row goes back
        let before = rows(&e);
        assert!(!e.list_press(LayerList::Rows, 1, Vec2::new(300.0 - 1.5 * SWIPE_BUTTON, 10.0), 300.0, 400.0, 2.0));
        assert_eq!(rows(&e).len(), before.len() + 1);
        assert!(e.swipe_view(2.05).is_some_and(|v| v.animating && v.offset < 0.0));
        assert!(e.swipe_view(2.5).is_none());
        // a locked row uncovers the same two
        e.set_layer_locked(0, true);
        swipe_left(&mut e, LayerList::Rows, 0, 150.0, 5.0);
        let titles = e.swipe_view(6.0).map(|v| v.buttons.iter().map(|b| b.title.clone()).collect::<Vec<_>>());
        assert_eq!(titles, Some(vec!["Duplicate".to_owned(), "Delete".to_owned()]));
        // a press on another row picks it as any press does, and the swiped row's actions stay out
        let n = rows(&e).len();
        assert!(e.list_press(LayerList::Rows, 1, Vec2::new(20.0, 10.0), 300.0, 400.0, 7.0));
        assert!(e.list_release(7.05));
        assert_eq!(rows(&e).len(), n);
        let out = |e: &mut Editor, t: f64| e.swipe_views(t).iter().map(|v| (v.index, v.offset)).collect::<Vec<_>>();
        assert_eq!(out(&mut e, 7.5), vec![(0, -2.0 * SWIPE_BUTTON)]);
        // a second row swiped: both out together
        swipe_left(&mut e, LayerList::Rows, 2, 150.0, 8.0);
        assert_eq!(out(&mut e, 9.0), vec![(0, -2.0 * SWIPE_BUTTON), (2, -2.0 * SWIPE_BUTTON)]);
        // Delete on the second one: it goes, the first stays out
        assert!(!e.list_press(LayerList::Rows, 2, Vec2::new(299.0, 10.0), 300.0, 400.0, 9.0));
        assert_eq!(rows(&e).len(), n - 1);
        assert_eq!(out(&mut e, 10.0), vec![(0, -2.0 * SWIPE_BUTTON)]);
        // the first pressed beside its actions (or swiped back to the right from there): they go
        // back, the press taken by that alone (nothing more selected, nothing picked)
        let beside = e.secondary_rows.clone();
        let picked = e.layer;
        assert!(!e.list_press(LayerList::Rows, 0, Vec2::new(60.0, 10.0), 300.0, 400.0, 10.0));
        for k in 1..=4 {
            e.list_move(Vec2::new(60.0 + 15.0 * k as f32, 10.0), 10.0 + 0.01 * k as f64);
        }
        assert!(!e.list_release(10.05));
        assert_eq!(e.secondary_rows, beside);
        assert_eq!(e.layer, picked);
        assert!(out(&mut e, 11.0).is_empty());
        // the Layers panel's rows show theirs one at a time, a press elsewhere sending them back
        assert!(e.add_drawing_layer());
        swipe_left(&mut e, LayerList::DrawingLayers, 0, 150.0, 12.0);
        assert!(!e.list_press(LayerList::DrawingLayers, 1, Vec2::new(20.0, 10.0), 300.0, 400.0, 13.0));
        assert!(out(&mut e, 14.0).is_empty());
        // a short swipe left goes back by itself
        swipe_left(&mut e, LayerList::Rows, 0, 40.0, 10.0);
        assert!(e.swipe_view(10.1).is_none());
    }

    #[test]
    fn a_press_on_a_row_beside_its_actions_only_sends_it_back() {
        let mut e = editor();
        let shown = |e: &mut Editor, list: LayerList, t: f64| {
            e.swipe_views(t).iter().filter(|v| v.list == list).map(|v| (v.index, v.offset)).collect::<Vec<_>>()
        };
        // two timeline rows out together
        swipe_left(&mut e, LayerList::Rows, 0, 150.0, 0.0);
        swipe_left(&mut e, LayerList::Rows, 1, 150.0, 1.0);
        let full = -2.0 * SWIPE_BUTTON;
        assert_eq!(shown(&mut e, LayerList::Rows, 2.0), vec![(0, full), (1, full)]);
        // a tap on the second beside its actions (before its eye): it goes back alone, the tap
        // neither picks it nor opens its menu
        let (picked, n) = (e.layer, rows(&e).len());
        assert!(!e.list_press(LayerList::Rows, 1, Vec2::new(40.0, 10.0), 300.0, 400.0, 3.0));
        assert!(!e.list_release(3.05));
        assert_eq!((e.layer, rows(&e).len()), (picked, n));
        assert!(e.swipe_views(3.1).iter().any(|v| v.index == 1 && v.animating));
        assert_eq!(shown(&mut e, LayerList::Rows, 4.0), vec![(0, full)]);
        // the same in the Layers panel: the layer stays, its actions go back
        assert!(e.add_drawing_layer());
        swipe_left(&mut e, LayerList::DrawingLayers, 0, 150.0, 5.0);
        assert_eq!(shown(&mut e, LayerList::DrawingLayers, 6.0), vec![(0, -3.0 * SWIPE_BUTTON)]);
        let layers = e.drawing_layers().len();
        assert!(!e.list_press(LayerList::DrawingLayers, 0, Vec2::new(40.0, 10.0), 300.0, 400.0, 6.0));
        assert_eq!(e.drawing_layers().len(), layers);
        assert!(shown(&mut e, LayerList::DrawingLayers, 7.0).is_empty());
    }

    #[test]
    fn a_layer_swiped_left_uncovers_its_actions_and_a_bone_none() {
        let mut e = editor();
        assert!(e.add_drawing_layer());
        swipe_left(&mut e, LayerList::DrawingLayers, 0, 150.0, 0.0);
        let n = e.drawing_layers().len();
        assert!(!e.list_press(LayerList::DrawingLayers, 0, Vec2::new(299.0, 10.0), 300.0, 400.0, 1.0));
        assert_eq!(e.drawing_layers().len(), n - 1);
        // the paper's row never swipes
        let paper = e.list_items(LayerList::Rows).len() - 1;
        assert!(!e.list_press(LayerList::Rows, paper, Vec2::new(250.0, 10.0), 300.0, 400.0, 2.0));
    }

    #[test]
    fn a_scene_swiped_left_renames_duplicates_or_deletes_and_a_dragged_one_moves() {
        let mut e = editor();
        assert!(e.add_scene());
        assert!(e.rename_scene(1, " Intro "));
        let names = |e: &Editor| e.scenes().0;
        assert_eq!(names(&e), vec!["Scene 1".to_owned(), "Intro".to_owned()]);
        assert!(!e.rename_scene(1, "  "));
        // Rename is the interface's: the name edited in place
        swipe_left(&mut e, LayerList::Scenes, 0, 150.0, 0.0);
        let titles = e.swipe_view(1.0).map(|v| v.buttons.iter().map(|b| b.title.clone()).collect::<Vec<_>>());
        assert_eq!(titles, Some(vec!["Rename".to_owned(), "Duplicate".to_owned(), "Delete".to_owned()]));
        assert!(!e.list_press(LayerList::Scenes, 0, Vec2::new(300.0 - 2.5 * SWIPE_BUTTON, 10.0), 300.0, 400.0, 1.0));
        assert_eq!(e.take_swipe_outcome(), Some(SwipeOutcome::RenameScene { index: 0 }));
        assert_eq!(e.take_swipe_outcome(), None);
        // Duplicate: the copy right after it under the same name, the open scene (Intro) staying open
        swipe_left(&mut e, LayerList::Scenes, 0, 150.0, 2.0);
        assert!(!e.list_press(LayerList::Scenes, 0, Vec2::new(300.0 - 1.5 * SWIPE_BUTTON, 10.0), 300.0, 400.0, 3.0));
        assert_eq!(names(&e), vec!["Scene 1".to_owned(), "Scene 1".to_owned(), "Intro".to_owned()]);
        assert_ne!(e.project.scenes[0].id, e.project.scenes[1].id);
        assert_eq!(e.scenes().1, 2);
        // a scene held and dragged to the top moves there; the open one stays open
        assert!(e.list_press(LayerList::Scenes, 2, Vec2::new(150.0, 125.0), 300.0, 400.0, 4.0));
        e.list_move(Vec2::new(150.0, 126.0), 4.6);
        e.list_move(Vec2::new(150.0, 60.0), 4.7);
        e.list_move(Vec2::new(150.0, 5.0), 4.8);
        e.list_release(4.9);
        assert_eq!(names(&e), vec!["Intro".to_owned(), "Scene 1".to_owned(), "Scene 1".to_owned()]);
        assert_eq!(e.scenes().1, 0);
        // Delete the open one: the one in its place opens; one undo step brings it back, open
        swipe_left(&mut e, LayerList::Scenes, 0, 150.0, 6.0);
        assert!(!e.list_press(LayerList::Scenes, 0, Vec2::new(299.0, 10.0), 300.0, 400.0, 7.0));
        assert_eq!(names(&e), vec!["Scene 1".to_owned(), "Scene 1".to_owned()]);
        assert_eq!(e.scenes().1, 0);
        e.undo();
        assert_eq!(names(&e)[0], "Intro");
        assert_eq!(e.scenes().1, 0);
        // the last scene deleted: a new empty one takes its place
        let mut one = editor();
        assert!(one.delete_scene(0));
        assert_eq!(one.scenes(), (vec!["Scene 1".to_owned()], 0));
        assert!(one.clip().is_some_and(|c| c.layers.len() == 1));
    }

    #[test]
    fn each_scene_keeps_its_own_onion_skin_through_moves_and_undo() {
        let mut e = editor();
        e.set_onion_skin(true);
        assert!(e.add_scene());
        assert!(!e.onion_enabled);
        assert!(e.move_scene(1, 0));
        // the open scene (now first) keeps its own, the other its own
        assert!(!e.onion_enabled);
        e.select_scene(1);
        assert!(e.onion_enabled);
        e.undo();
        e.select_scene(0);
        assert!(e.onion_enabled);
    }
}
