//! The Transform Hierarchy popover and transform rows, for the interfaces.

use crate::Session;
use crate::editor::hierarchy::{
    self as h, HierarchyDragView, HierarchyDrop, HierarchyHover, HierarchyList, HierarchyLists,
};
use crate::editor::reorder;

/// The popover's measures (points; see `editor::hierarchy`), for an interface that can't read the
/// constants.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct HierarchySizes {
    pub width: f32,
    pub height: f32,
    pub title_left: f32,
    pub title_top: f32,
    pub title_size: f32,
    pub labels_top: f32,
    pub label_size: f32,
    pub tree_label_left: f32,
    pub lists_top: f32,
    pub all_width: f32,
    pub row: f32,
    pub hold: f32,
    pub tree_corner: f32,
    pub empty_icon: f32,
    pub empty_icon_rise: f32,
    pub hint_width: f32,
    pub hint_height: f32,
    pub hint_size: f32,
    pub cell_menu_width: f32,
    /// The title's and the labels' heights (each line centred in its height from its top).
    pub title_height: f32,
    pub label_height: f32,
    pub name_inset: f32,
    pub name_size: f32,
    pub arrow_box: f32,
    pub arrow_x: f32,
    pub arrow_rise: f32,
    pub tree_name_x: f32,
    pub row_radius: f32,
    pub label_alpha: f32,
    pub hint_alpha: f32,
    /// A held row lifts `lift_scale` times its size over `lift_seconds`; a press moved `hold_slop`
    /// before the hold scrolls its list instead, or takes the row along (see [`hierarchy_pulls`]); a
    /// lifted row follows the pointer once it moved
    /// `drag_start`; while it is dragged the other rows slide to their places over
    /// `slide_seconds`.
    pub lift_scale: f32,
    pub lift_seconds: f32,
    pub hold_slop: f32,
    pub drag_start: f32,
    pub slide_seconds: f32,
    /// A transform row's cell's pattern: its tile and alpha.
    pub pattern_width: f32,
    pub pattern_height: f32,
    pub pattern_alpha: f32,
}

/// The popover's measures.
#[uniffi::export]
pub fn hierarchy_sizes() -> HierarchySizes {
    HierarchySizes {
        width: h::POPOVER_WIDTH,
        height: h::POPOVER_HEIGHT,
        title_left: h::TITLE_LEFT,
        title_top: h::TITLE_TOP,
        title_size: h::TITLE_SIZE,
        labels_top: h::LABELS_TOP,
        label_size: h::LABEL_SIZE,
        tree_label_left: h::TREE_LABEL_LEFT,
        lists_top: h::LISTS_TOP,
        all_width: h::ALL_WIDTH,
        row: h::ROW,
        hold: h::HOLD as f32,
        tree_corner: h::TREE_CORNER,
        empty_icon: h::EMPTY_ICON,
        empty_icon_rise: h::EMPTY_ICON_RISE,
        hint_width: h::HINT_WIDTH,
        hint_height: h::HINT_HEIGHT,
        hint_size: h::HINT_SIZE,
        cell_menu_width: h::CELL_MENU_WIDTH,
        title_height: h::TITLE_HEIGHT,
        label_height: h::LABEL_HEIGHT,
        name_inset: h::NAME_INSET,
        name_size: h::NAME_SIZE,
        arrow_box: h::ARROW_BOX,
        arrow_x: h::ARROW_X,
        arrow_rise: h::ARROW_RISE,
        tree_name_x: h::TREE_NAME_X,
        row_radius: h::ROW_RADIUS,
        label_alpha: h::LABEL_ALPHA,
        hint_alpha: h::HINT_ALPHA,
        lift_scale: reorder::LIFT_SCALE,
        lift_seconds: reorder::ANIMATION_SECONDS as f32,
        hold_slop: reorder::HOLD_SLOP,
        drag_start: reorder::START_DISTANCE,
        slide_seconds: reorder::SLIDE_SECONDS as f32,
        pattern_width: h::PATTERN_WIDTH,
        pattern_height: h::PATTERN_HEIGHT,
        pattern_alpha: h::PATTERN_ALPHA,
    }
}

/// The empty tree's hint (our own words).
#[uniffi::export]
pub fn hierarchy_hint() -> String {
    "Drag rows here to make them follow one another".to_owned()
}

/// Whether a press on a row that moved by (`dx`, `dy`) points past [`HierarchySizes::hold_slop`]
/// before the hold was up takes the row along at once (pulled sideways, or by a mouse) instead of
/// scrolling its list.
#[uniffi::export]
pub fn hierarchy_pulls(dx: f32, dy: f32, mouse: bool) -> bool {
    h::pulls(dx, dy, mouse)
}

#[uniffi::export]
impl Session {
    /// The popover's two lists: the rows not in the hierarchy, and its tree.
    pub fn hierarchy_lists(&self) -> HierarchyLists {
        self.edit(|e| e.hierarchy_lists())
    }

    /// Where a row let go `y` points below the top of the tree's list (its scroll taken in)
    /// lands.
    pub fn hierarchy_drop_at(&self, y: f32) -> HierarchyDrop {
        self.edit(|e| e.hierarchy_drop_at(y))
    }

    /// Row `id` dragged out of list `from` with the pointer over list `over` (none: neither) `y`
    /// below its first row's top (its scroll taken in), while it would have landed as `was` said:
    /// where the lists' rows show and where it would land now.
    pub fn hierarchy_drag(
        &self,
        id: u64,
        from: HierarchyList,
        over: Option<HierarchyList>,
        y: f32,
        was: Option<HierarchyHover>,
    ) -> HierarchyDragView {
        self.edit(|e| e.hierarchy_drag(id, from, over, y, was))
    }

    /// Lands row `id` where `drop` says (one undo step, the rows moved staying where they show);
    /// whether anything changed.
    pub fn hierarchy_drop(&self, id: u64, drop: HierarchyDrop) -> bool {
        self.edit(|e| e.hierarchy_drop(id, drop))
    }

    /// The menu a tap on row `index`'s cell opens (a transform row's one item, which opens the
    /// popover); none for other rows.
    pub fn row_cell_menu(&self, index: u32) -> Option<String> {
        self.edit(|e| {
            let row = e.clip()?.layers.get(index as usize)?;
            row.is_transform_layer().then(|| h::EDIT_HIERARCHY.to_owned())
        })
    }
}
