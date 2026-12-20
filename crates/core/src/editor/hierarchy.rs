//! Transform layers and the Transform Hierarchy popover in the editor.
//!
//! Add Layer's Transform Layer puts in a row that draws nothing and only carries a transform. The
//! timeline's hierarchy button (and a transform row's cell menu) opens a popover of two lists:
//! every row not in the scene's transform hierarchy, and the hierarchy as a tree. Rows dragged
//! from the first list into the tree join it (a root on the empty ground, a child on a row's
//! middle, a sibling above it on its upper edge); dragged within the tree they move; dragged back
//! they leave it with everything under them. Every move keeps each moved row where it shows at the
//! current frame (its transform made over in its new parent's space, keyed where it is keyed), one
//! undo step.

use crate::editor::Step;
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::hierarchy::{self, Hierarchy};
use tooncraft_engine::project::{Clip, Id};
use tooncraft_engine::transform::Transform;

use super::Editor;
use super::transform::Rule;

/// The popover: its size, its title (left, top, size), the two lists' labels (top, size, the
/// tree's left), where the lists start, the first list's width, the rows' height, the indent a
/// level and the most indent, the hold before a row lifts (seconds), and the share of a tree row
/// at its top that drops beside it rather than into it (points).
pub const POPOVER_WIDTH: f32 = 400.0;
pub const POPOVER_HEIGHT: f32 = 500.0;
pub const TITLE_LEFT: f32 = 20.0;
pub const TITLE_TOP: f32 = 20.0;
pub const TITLE_SIZE: f32 = 20.0;
pub const LABELS_TOP: f32 = 59.0;
pub const LABEL_SIZE: f32 = 15.0;
pub const TREE_LABEL_LEFT: f32 = 170.0;
pub const LISTS_TOP: f32 = 88.0;
pub const ALL_WIDTH: f32 = 150.0;
pub const ROW: f32 = 50.0;
pub const INDENT: f32 = 12.0;
pub const MOST_INDENT: f32 = 130.0;
pub const HOLD: f64 = 0.2;
pub const BESIDE_SHARE: f32 = 0.15;
/// The tree's ground's corner (its bottom right only), the empty tree's icon (its side, its middle
/// above the ground's) and hint (its width, height and text size).
pub const TREE_CORNER: f32 = 14.0;
pub const EMPTY_ICON: f32 = 40.0;
pub const EMPTY_ICON_RISE: f32 = 50.0;
pub const HINT_WIDTH: f32 = 125.0;
pub const HINT_HEIGHT: f32 = 100.0;
pub const HINT_SIZE: f32 = 14.0;
/// A transform row's cell menu's width.
pub const CELL_MENU_WIDTH: f32 = 280.0;
/// The title's and the labels' heights: each line of text is centred in its height from its top.
pub const TITLE_HEIGHT: f32 = 21.0;
pub const LABEL_HEIGHT: f32 = 18.0;
/// The lists' rows: a name's left and size, the tree's arrow (its side, its middle's left and how
/// far above the row's middle it sits) and the name after it (from the row's ground's left), and
/// the ground's corners. A name too long for its row ends in an ellipsis [`NAME_END`] before the
/// row's right edge.
pub const NAME_INSET: f32 = 14.0;
pub const NAME_SIZE: f32 = 15.0;
pub const NAME_END: f32 = 14.0;
pub const ARROW_BOX: f32 = 38.0;
pub const ARROW_X: f32 = 31.5;
pub const ARROW_RISE: f32 = 3.5;
pub const TREE_NAME_X: f32 = 68.5;
pub const ROW_RADIUS: f32 = 4.0;
/// The foreground's alpha in the lists' labels, and in the empty tree's icon and hint.
pub const LABEL_ALPHA: f32 = 0.7;
pub const HINT_ALPHA: f32 = 0.3;
/// A transform row's cell: its pattern's tile (one frame wide at the timeline's width) and the
/// pattern's alpha over the cell.
pub const PATTERN_WIDTH: f32 = 80.0;
pub const PATTERN_HEIGHT: f32 = 50.0;
pub const PATTERN_ALPHA: f32 = 0.2;

/// A row of either list: the row's id and name, how deep it is in the tree (0 in the first list),
/// its ground's indent, and its name's left (from the list's left) and the room the name has
/// there (a name wider ends in an ellipsis).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct HierarchyRow {
    pub id: u64,
    pub name: String,
    pub depth: u32,
    pub indent: f32,
    pub name_left: f32,
    pub name_room: f32,
}

impl HierarchyRow {
    /// Row `id` called `name`, `depth` deep, its ground `indent` in, in the first list or (with
    /// `tree`) the tree: its name after the tree's arrow there, in both lists ending [`NAME_END`]
    /// before the row's right edge.
    fn new(id: Id, name: String, depth: u32, indent: f32, tree: bool) -> HierarchyRow {
        let (width, inset) = if tree { (POPOVER_WIDTH - ALL_WIDTH, TREE_NAME_X) } else { (ALL_WIDTH, NAME_INSET) };
        let name_left = indent + inset;
        HierarchyRow { id, name, depth, indent, name_left, name_room: (width - NAME_END - name_left).max(0.0) }
    }
}

/// The popover's two lists: the rows not in the hierarchy (the timeline's order, groups' members
/// flat, the paper left out) and the hierarchy's tree (the last root first, parents above their
/// children).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct HierarchyLists {
    pub all: Vec<HierarchyRow>,
    pub tree: Vec<HierarchyRow>,
}

/// Where a row dragged in the popover lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum HierarchyDrop {
    /// Back in the first list: out of the hierarchy with what is under it.
    Remove,
    /// On the tree's empty ground: a root, at the bottom.
    Root,
    /// On a tree row's upper edge: beside it, above it.
    Above { id: u64 },
    /// On the rest of a tree row: under it, the first of its children.
    Into { id: u64 },
}

/// The popover's two lists: the rows not in the hierarchy, and its tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum HierarchyList {
    All,
    Tree,
}

/// Where a row dragged in the popover would land with the pointer where it is: the list it is
/// over (none: over neither), where that list makes room for it (before which of the rows still
/// showing there; their count: after the last; none when it goes into a row or nowhere), and what
/// letting go there does (none: nothing, it goes back).
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct HierarchyHover {
    pub list: Option<HierarchyList>,
    pub gap: Option<u32>,
    pub drop: Option<HierarchyDrop>,
}

/// What the popover's lists show while a row is dragged: where each row of the first list and of
/// the tree shows, its top from its list's first row's top (the list's scroll left out; none for
/// the row dragged and, in the tree, the rows riding along under it), and where it would land.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct HierarchyDragView {
    pub all_tops: Vec<Option<f32>>,
    pub tree_tops: Vec<Option<f32>>,
    pub hover: HierarchyHover,
}

/// A transform row's cell menu's one item.
pub const EDIT_HIERARCHY: &str = "Edit Transform Hierarchy";

/// Whether a press on a row that moved by (`dx`, `dy`) from where it went down, past the hold's slop
/// before the hold was up, takes the row along at once instead of scrolling its list: a mouse's
/// always (its wheel scrolls), a finger's when it is pulled sideways, toward the other list or a row
/// there (the lists scroll up and down only). Held first, a row goes along whichever way it is moved.
pub fn pulls(dx: f32, dy: f32, mouse: bool) -> bool {
    mouse || dx.abs() > dy.abs()
}

impl Editor {
    /// Add Layer › Transform Layer: a new transform layer above the selected row (inside it when
    /// it is an open group), selected; not put in the hierarchy. One undo step.
    pub fn add_transform_layer(&mut self) -> bool {
        let canvas = self.canvas_size();
        self.step(Step::NewTransformLayer, |e| {
            let row = e.project.new_transform_row(canvas);
            let at = e.layer;
            let Some(clip) = e.clip_mut() else { return false };
            let (place, depth) = super::groups::place_new(&clip.layers, at);
            let mut row = row;
            row.depth = depth;
            clip.layers.insert(place.min(clip.layers.len()), row);
            clip.settle_groups();
            e.layer = place;
            e.drawing_layer = 0;
            e.clear_secondary_in_step()
        })
    }

    /// Whether the selected row is a transform layer.
    pub fn transform_layer_selected(&self) -> bool {
        self.clip().and_then(|c| c.layers.get(self.layer)).is_some_and(|r| r.is_transform_layer())
    }

    /// The popover's lists.
    pub fn hierarchy_lists(&self) -> HierarchyLists {
        let Some(clip) = self.clip() else { return HierarchyLists { all: Vec::new(), tree: Vec::new() } };
        let name = |id: Id| clip.layers.iter().find(|r| r.id == id).map(|r| r.name.clone());
        let all = clip
            .layers
            .iter()
            .filter(|r| !clip.hierarchy.contains(r.id))
            .map(|r| HierarchyRow::new(r.id, r.name.clone(), 0, 0.0, false))
            .collect();
        let shown: Vec<(Id, usize)> =
            clip.hierarchy.shown().into_iter().filter(|(id, _)| clip.layers.iter().any(|r| r.id == *id)).collect();
        let deepest = shown.iter().map(|(_, d)| *d).max().unwrap_or(0);
        let tree = shown
            .into_iter()
            .filter_map(|(id, depth)| {
                Some(HierarchyRow::new(id, name(id)?, depth as u32, indent(depth, deepest), true))
            })
            .collect();
        HierarchyLists { all, tree }
    }

    /// Where a row let go `y` points below the top of the tree's list (its scroll taken in)
    /// lands: on a row's upper edge beside it, on the rest of it under it, below the rows a root.
    pub fn hierarchy_drop_at(&self, y: f32) -> HierarchyDrop {
        let tree = self.hierarchy_lists().tree;
        if !y.is_finite() || y < 0.0 {
            return HierarchyDrop::Root;
        }
        let i = (y / ROW).floor() as usize;
        match tree.get(i) {
            None => HierarchyDrop::Root,
            Some(r) if y - i as f32 * ROW < BESIDE_SHARE * ROW => HierarchyDrop::Above { id: r.id },
            Some(r) => HierarchyDrop::Into { id: r.id },
        }
    }

    /// Row `id` dragged out of list `from`, the pointer over list `over` (none: over neither) `y`
    /// below that list's first row's top (its scroll taken in), while it would have landed as
    /// `was` says: where the lists' rows show and where it would land now. Its place closes (in
    /// the tree with the rows under it, which ride along). Over the first list the rows make room
    /// above the row under the pointer's upper half and below its lower half; from the tree, let
    /// go there it leaves the hierarchy (from the first list nothing changes). Over the tree: on a
    /// row's upper [`BESIDE_SHARE`] room opens above it (beside it), on the rest no room opens (it
    /// goes in under it), below the rows room opens after the last (a root). Over the room made,
    /// it lands where it would have.
    pub fn hierarchy_drag(
        &self,
        id: Id,
        from: HierarchyList,
        over: Option<HierarchyList>,
        y: f32,
        was: Option<HierarchyHover>,
    ) -> HierarchyDragView {
        let lists = self.hierarchy_lists();
        let all_gone = gone(&lists.all, id, from == HierarchyList::All, false);
        let tree_gone = gone(&lists.tree, id, from == HierarchyList::Tree, true);
        let hover = match over {
            None => HierarchyHover { list: None, gap: None, drop: None },
            Some(list) => {
                let (rows, hidden) = match list {
                    HierarchyList::All => (&lists.all, &all_gone),
                    HierarchyList::Tree => (&lists.tree, &tree_gone),
                };
                let shown: Vec<Id> = rows.iter().zip(hidden).filter(|(_, h)| !**h).map(|(r, _)| r.id).collect();
                let was = was.filter(|w| w.list == Some(list));
                hover_at(list, &shown, y, was, from)
            }
        };
        let tops = |list: HierarchyList, hidden: &[bool]| -> Vec<Option<f32>> {
            let gap = hover.gap.filter(|_| hover.list == Some(list)).map(|g| g as usize);
            let mut k = 0usize;
            hidden
                .iter()
                .map(|h| {
                    if *h {
                        return None;
                    }
                    let top = k as f32 * ROW + if gap.is_some_and(|at| k >= at) { ROW } else { 0.0 };
                    k += 1;
                    Some(top)
                })
                .collect()
        };
        HierarchyDragView {
            all_tops: tops(HierarchyList::All, &all_gone),
            tree_tops: tops(HierarchyList::Tree, &tree_gone),
            hover,
        }
    }

    /// Lands row `id` where `drop` says: one undo step, every row moved staying where it shows
    /// at the current frame. False when nothing changed (or it would follow itself).
    pub fn hierarchy_drop(&mut self, id: Id, drop: HierarchyDrop) -> bool {
        let Some(clip) = self.clip() else { return false };
        if clip.layers.iter().all(|r| r.id != id) {
            return false;
        }
        let Some(hierarchy) = moved_hierarchy(&clip.hierarchy, id, drop) else { return false };
        if hierarchy == clip.hierarchy {
            return false;
        }
        // the rows that change parent: the one dropped (removing it takes those under it too)
        let mut moved = vec![id];
        if drop == HierarchyDrop::Remove {
            moved.extend(clip.hierarchy.descendants(id));
        }
        let mut after = clip.clone();
        after.hierarchy = hierarchy.clone();
        after.settle_groups();
        let edits = kept_places(clip, &after, &moved, self.frame);
        let (auto, first, easing) =
            (self.auto_keys && self.keyframe_mode, self.first_frame_key, self.default_easing.clone());
        self.step(Step::Hierarchy, |e| {
            let Some(clip) = e.clip_mut() else { return false };
            clip.hierarchy = hierarchy;
            for edit in &edits {
                let rule = Rule { local: edit.local, auto, first, easing: &easing };
                let Some(r) = clip.layers.iter_mut().find(|r| r.id == edit.row) else { continue };
                match edit.layer {
                    None => rule.apply(&mut r.transform, &mut r.keyframes, &edit.was, &edit.now),
                    Some(l) => {
                        let found = r.drawings.iter_mut().flat_map(|d| d.layers.iter_mut()).find(|x| x.id == l);
                        if let Some(x) = found {
                            rule.apply(&mut x.transform, &mut x.keyframes, &edit.was, &edit.now);
                        }
                    }
                }
            }
            clip.settle_groups();
            true
        })
    }
}

/// Which of `rows` (a list as it shows) don't show while row `id` is dragged out of it (`from`):
/// that row and, in the tree (`tree`), the rows under it after it.
fn gone(rows: &[HierarchyRow], id: Id, from: bool, tree: bool) -> Vec<bool> {
    let mut out = Vec::with_capacity(rows.len());
    let mut riding: Option<u32> = None;
    for r in rows {
        if let Some(depth) = riding {
            if r.depth > depth {
                out.push(true);
                continue;
            }
            riding = None;
        }
        let dragged = from && r.id == id;
        if dragged && tree {
            riding = Some(r.depth);
        }
        out.push(dragged);
    }
    out
}

/// Where a row dragged out of list `from` lands over `list`, whose rows still showing are `shown`
/// (in order), with the pointer `y` below its first row's top, while it would have landed as `was`
/// (over this list) says: see [`Editor::hierarchy_drag`].
fn hover_at(
    list: HierarchyList,
    shown: &[Id],
    y: f32,
    was: Option<HierarchyHover>,
    from: HierarchyList,
) -> HierarchyHover {
    // the rows as they show with the room already made (over it, the pointer is on the top of the
    // row after it, so the row lands there still)
    let gap = was.and_then(|w| w.gap).map(|g| g as usize);
    let y = if y.is_finite() { y } else { 0.0 };
    // from the tree, let go over the first list it leaves the hierarchy
    let remove = (list == HierarchyList::All && from == HierarchyList::Tree).then_some(HierarchyDrop::Remove);
    let at = |gap: usize, drop: Option<HierarchyDrop>| HierarchyHover {
        list: Some(list),
        gap: Some(u32::try_from(gap).unwrap_or(u32::MAX)),
        drop,
    };
    for (k, &id) in shown.iter().enumerate() {
        let top = k as f32 * ROW + if gap.is_some_and(|g| k >= g) { ROW } else { 0.0 };
        if y >= top + ROW {
            continue;
        }
        // (above the first row: on its top)
        let share = ((y - top) / ROW).max(0.0);
        return match list {
            HierarchyList::All => at(if share < 0.5 { k } else { k + 1 }, remove),
            HierarchyList::Tree if share < BESIDE_SHARE => at(k, Some(HierarchyDrop::Above { id })),
            HierarchyList::Tree => {
                HierarchyHover { list: Some(list), gap: None, drop: Some(HierarchyDrop::Into { id }) }
            }
        };
    }
    // below the rows: after the last (in the tree a root, at the bottom)
    let drop = match list {
        HierarchyList::All => remove,
        HierarchyList::Tree => Some(HierarchyDrop::Root),
    };
    at(shown.len(), drop)
}

/// The ground indent of a tree row `depth` deep among rows at most `deepest` deep.
fn indent(depth: usize, deepest: usize) -> f32 {
    let step = if deepest == 0 { INDENT } else { INDENT.min(MOST_INDENT / deepest as f32) };
    (step * depth as f32).min(MOST_INDENT)
}

/// `h` with `id` landed where `drop` says; none when it can't land there.
fn moved_hierarchy(h: &Hierarchy, id: Id, drop: HierarchyDrop) -> Option<Hierarchy> {
    let mut out = h.clone();
    match drop {
        HierarchyDrop::Remove => {
            if !h.contains(id) {
                return None;
            }
            out.remove_with_children(id);
        }
        HierarchyDrop::Root => {
            out.remove_keeping_children(id);
            out.add(id, None, 0);
        }
        HierarchyDrop::Into { id: t } => {
            if !h.contains(t) || h.would_loop(id, t) {
                return None;
            }
            out.remove_keeping_children(id);
            let n = out.children_of(t).len();
            out.add(id, Some(t), n);
        }
        HierarchyDrop::Above { id: t } => {
            if t == id || !h.contains(t) {
                return None;
            }
            let parent = h.parent_of(t);
            if parent.is_some_and(|p| h.would_loop(id, p)) {
                return None;
            }
            out.remove_keeping_children(id);
            let list = match parent {
                Some(p) => out.children_of(p).to_vec(),
                None => out.roots.clone(),
            };
            let at = list.iter().position(|x| *x == t).map_or(list.len(), |k| k + 1);
            out.add(id, parent, at);
        }
    }
    Some(out)
}

/// A transform made over so its row (or one of its drawings' layers) stays where it shows: what
/// it showed at `local` (its own frames) and what it takes.
struct KeptPlace {
    row: Id,
    layer: Option<Id>,
    local: i64,
    was: Transform,
    now: Transform,
}

/// What keeps each of the `moved` rows of `before` where it shows at scene frame `frame` once the
/// hierarchy is `after`'s: a row with a transform of its own (a transform layer, a group of rows,
/// the camera) takes it over; a row of drawings has each of its drawings' top-level layers take
/// theirs over (at the frame for the drawing there, at their first frame for the others).
fn kept_places(before: &Clip, after: &Clip, moved: &[Id], frame: u32) -> Vec<KeptPlace> {
    let mut out = Vec::new();
    for &id in moved {
        let (Some(r0), Some(r1)) =
            (before.layers.iter().find(|r| r.id == id), after.layers.iter().find(|r| r.id == id))
        else {
            continue;
        };
        if r0.is_group() || r0.is_transform_layer() || r0.is_camera() {
            let local = i64::from(frame) - 1;
            let was = r0.transform.tweened(&r0.keyframes, local);
            let world = was.matrix().then(r0.parents_at_frame(frame, false));
            let parent = r1.parents_at_frame(frame, false);
            if let Some(now) = hierarchy::kept_in(world, parent, was.pivot_point(), &was) {
                out.push(KeptPlace { row: id, layer: None, local, was, now });
            }
            continue;
        }
        for d in &r0.drawings {
            let at = if d.covers(frame) { frame } else { d.start };
            let local = i64::from(at) - i64::from(d.start);
            let (from, to) = (r0.parents_at_frame(at, false), r1.parents_at_frame(at, false));
            for l in d.layers.iter().filter(|l| l.depth == 0) {
                let was = l.transform.tweened(&l.keyframes, local);
                let world = was.matrix().then(from);
                if let Some(now) = hierarchy::kept_in(world, to, was.pivot_point(), &was) {
                    out.push(KeptPlace { row: id, layer: Some(l.id), local, was, now });
                }
            }
        }
    }
    // nothing to write where nothing moves
    out.retain(|k| !same(&k.was, &k.now));
    out
}

fn same(a: &Transform, b: &Transform) -> bool {
    let near = |x: f32, y: f32| (x - y).abs() < 1e-4;
    let v = |p: Vec2, q: Vec2| near(p.x, q.x) && near(p.y, q.y);
    v(a.position, b.position) && near(a.rotation, b.rotation) && v(a.scale, b.scale)
}

#[cfg(test)]
mod tests;
