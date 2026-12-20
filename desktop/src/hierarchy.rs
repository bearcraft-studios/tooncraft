//! The Transform Hierarchy popover in egui (from the timeline's hierarchy button, or a transform
//! row's cell menu) and a transform row's cell. The popover lists every row not in the scene's
//! transform hierarchy beside the hierarchy's tree; a row held a moment lifts and can be dragged
//! from one list to the other or within the tree, the rows sliding to make room where it would
//! land. What the lists hold, where the rows show while one is dragged, where it lands and what
//! landing does are the core's.

use egui::emath::TSTransform;
use egui::text::{LayoutJob, TextWrapping};
use egui::{Align2, CornerRadius, FontId, LayerId, Order, Painter, Pos2, Rect, Ui, pos2, vec2};
use tooncraft_core::{
    HierarchyDragView, HierarchyHover, HierarchyList, HierarchyRow, HierarchySizes, Session, chrome, hierarchy_hint,
    hierarchy_pulls, hierarchy_sizes,
};

use crate::icons::{self, Icon};
use crate::scroll::ScrollList;
use crate::ui::{c, theme};

/// The popover's own state: where the hierarchy button's top middle is (the popover points at
/// it), how far each list is scrolled (the first list, then the tree), a press on a row, and
/// while it is dragged what the core says the lists show.
#[derive(Default)]
pub struct HierarchyUi {
    pub button: Pos2,
    scroll: [f32; 2],
    press: Option<Press>,
    view: Option<HierarchyDragView>,
}

/// A press on a row: the row, its list (0 the first, 1 the tree), where and when it began, whether
/// it is a finger's, and what it has become.
struct Press {
    id: u64,
    list: usize,
    start: Pos2,
    since: f64,
    finger: bool,
    phase: Phase,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    /// Down, not yet held long enough to lift.
    Holding,
    /// Moved before the lift, up or down by a finger: its list scrolls with it.
    Scrolling,
    /// Lifted at time `at`, the pointer then at `from`.
    Lifted { at: f64, from: Pos2 },
    /// The row follows the pointer.
    Dragging,
}

/// The popover above `anchor` (the hierarchy button's top middle): the title, the two lists'
/// labels, the first list and the tree on its own ground (when empty its icon and hint), and the
/// row being dragged. Returns the card.
pub fn popover(ui: &mut Ui, session: &Session, st: &mut HierarchyUi, anchor: Pos2) -> Rect {
    let z = hierarchy_sizes();
    let lists = session.hierarchy_lists();
    let size = vec2(z.width, z.height);
    crate::popovers::card_above(ui, "hierarchy popover", anchor, size, |ui, r| {
        let p = ui.painter().clone();
        let at = |x: f32, y: f32| r.min + vec2(x, y);
        let fg = c(theme().foreground);
        // each line of text centred in its height
        let title = crate::ui::semibold(z.title_size);
        let title_at = at(z.title_left, z.title_top + z.title_height / 2.0);
        p.text(title_at, Align2::LEFT_CENTER, "Transform Hierarchy", title, fg);
        let label = FontId::proportional(z.label_size);
        let grey = fg.gamma_multiply(z.label_alpha);
        let labels = z.labels_top + z.label_height / 2.0;
        p.text(at(z.title_left, labels), Align2::LEFT_CENTER, "All Layers", label.clone(), grey);
        p.text(at(z.tree_label_left, labels), Align2::LEFT_CENTER, "Hierarchy", label, grey);
        let areas = [
            Rect::from_min_max(at(0.0, z.lists_top), at(z.all_width, z.height)),
            Rect::from_min_max(at(z.all_width, z.lists_top), r.max),
        ];
        // the tree's ground, its bottom right corner the card's
        let corner = CornerRadius { nw: 0, ne: 0, sw: 0, se: z.tree_corner as u8 };
        p.rect_filled(areas[1], corner, c(theme().background2));
        let rows = [lists.all.as_slice(), lists.tree.as_slice()];
        input(ui, session, st, &z, areas, rows);

        let now = ui.input(|i| i.time);
        let press = st.press.as_ref().map(|q| (q.id, q.list, q.phase));
        let dragging = press.filter(|q| q.2 == Phase::Dragging);
        for (k, area) in areas.iter().enumerate() {
            let clip = p.with_clip_rect(area.intersect(p.clip_rect()));
            let list = rows.get(k).copied().unwrap_or_default();
            // while a row is dragged, each where the core puts it (the dragged row and what rides
            // along under it nowhere), sliding there
            let tops = st.view.as_ref().map(|v| if k == 0 { &v.all_tops } else { &v.tree_tops });
            for (i, row) in list.iter().enumerate() {
                let target = match tops {
                    Some(tops) => match tops.get(i).copied().flatten() {
                        Some(top) => top,
                        None => continue,
                    },
                    None => i as f32 * z.row,
                };
                let id = ui.scope_id().with(("hierarchy row", k, row.id));
                let top = ui.ctx().animate_value_with_time(id, target, z.slide_seconds);
                let place = row_rect(*area, top, z.row, st.scroll.get(k).copied().unwrap_or(0.0));
                match press.filter(|q| q.0 == row.id && q.1 == k) {
                    // its place stays empty while it follows the pointer
                    Some((.., Phase::Dragging)) => continue,
                    // lifted: grown in its place, over the rest
                    Some((.., Phase::Lifted { at, .. })) => {
                        let t = ((now - at) / f64::from(z.lift_seconds.max(1e-3))).clamp(0.0, 1.0) as f32;
                        let scale = 1.0 + (z.lift_scale - 1.0) * t * t * (3.0 - 2.0 * t);
                        let layer = LayerId::new(Order::Tooltip, ui.scope_id().with("hierarchy lifted row"));
                        let centre = place.center().to_vec2();
                        ui.ctx().set_transform_layer(layer, TSTransform::new(centre * (1.0 - scale), scale));
                        draw_row(&ui.ctx().layer_painter(layer), place, row, k == 1, &z);
                    }
                    _ if place.intersects(*area) => draw_row(&clip, place, row, k == 1, &z),
                    _ => {}
                }
            }
        }
        // the empty tree: its icon over its hint, in the middle of its ground
        if lists.tree.is_empty() {
            let mid = areas[1].center();
            let tint = fg.gamma_multiply(z.hint_alpha);
            let icon = Rect::from_center_size(mid - vec2(0.0, z.empty_icon_rise), vec2(z.empty_icon, z.empty_icon));
            icons::draw_on(&p, icon, Icon::Hierarchy, tint, c(theme().background2));
            let hint = p.layout(hierarchy_hint(), FontId::proportional(z.hint_size), tint, z.hint_width);
            let top = mid.y - hint.size().y / 2.0;
            p.galley(pos2(mid.x - z.hint_width / 2.0, top), hint, tint);
        }
        // the dragged row, its own size, its middle under the pointer, over everything
        if let Some((id, k, _)) = dragging
            && let Some(row) = rows.get(k).and_then(|l| l.iter().find(|r| r.id == id))
            && let Some(pointer) = ui.input(|i| i.pointer.interact_pos())
            && let Some(area) = areas.get(k)
        {
            let place = Rect::from_center_size(pointer, vec2(area.width(), z.row));
            let layer = LayerId::new(Order::Tooltip, ui.scope_id().with("hierarchy dragged row"));
            draw_row(&ui.ctx().layer_painter(layer), place, row, k == 1, &z);
        }
    })
}

/// The place in list `area` scrolled by `scroll` of a row `height` tall whose top is `top` below the
/// list's first row's.
fn row_rect(area: Rect, top: f32, height: f32, scroll: f32) -> Rect {
    Rect::from_min_size(pos2(area.left(), area.top() + top - scroll), vec2(area.width(), height))
}

/// The lists' presses: the wheel scrolls the list under the pointer; a press on a row held
/// [`HierarchySizes::hold`] lifts it, moved first it scrolls its list (a mouse's, or a finger's pulled
/// sideways, takes the row along at once: see [`hierarchy_pulls`]); a lifted row moved follows
/// the pointer, the core saying where the rows show and where it would land, and let go it lands
/// there (over the tree in it, over the first list from the tree out of the hierarchy; anywhere
/// else nothing happens).
fn input(
    ui: &Ui,
    session: &Session,
    st: &mut HierarchyUi,
    z: &HierarchySizes,
    areas: [Rect; 2],
    rows: [&[HierarchyRow]; 2],
) {
    let (pressed, down, at, now, wheel) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.pointer.interact_pos(),
            i.time,
            i.smooth_scroll_delta.y,
        )
    });
    let HierarchyUi { scroll, press, view, .. } = st;
    if pressed
        && press.is_none()
        && let Some(p) = at
    {
        for (k, (area, list)) in areas.iter().zip(rows).enumerate() {
            if !area.contains(p) || !ui.rect_contains_pointer(*area) {
                continue;
            }
            let i = (p.y - area.top() + scroll.get(k).copied().unwrap_or(0.0)) / z.row;
            if let Some(row) = list.get(i.max(0.0) as usize).filter(|_| i >= 0.0) {
                let finger = ui.input(|i| crate::reorder::finger_in(&i.events));
                *press = Some(Press { id: row.id, list: k, start: p, since: now, finger, phase: Phase::Holding });
            }
        }
    }
    if let Some(q) = press.as_mut() {
        let p = at.unwrap_or(q.start);
        match q.phase {
            // moved before the hold: a mouse's press takes the row along (its wheel scrolls), a finger's
            // when it is pulled sideways, else it scrolls the list
            Phase::Holding if (p - q.start).length() > z.hold_slop => {
                let d = p - q.start;
                q.phase = if hierarchy_pulls(d.x, d.y, !q.finger) { Phase::Dragging } else { Phase::Scrolling };
            }
            Phase::Holding if now - q.since >= f64::from(z.hold) => q.phase = Phase::Lifted { at: now, from: p },
            Phase::Lifted { from, .. } if (p - from).length() > z.drag_start => q.phase = Phase::Dragging,
            _ => {}
        }
    }
    for (k, (area, list)) in areas.iter().zip(rows).enumerate() {
        let Some(s) = scroll.get_mut(k) else { continue };
        let name = if k == 0 { ScrollList::HierarchyAll } else { ScrollList::HierarchyTree };
        let over = ui.rect_contains_pointer(*area);
        let most = list.len() as f32 * z.row - area.height();
        // (the wheel waits while a row is pressed)
        let by = if over && press.is_none() { -wheel } else { 0.0 };
        let held = press.as_ref().filter(|q| q.list == k).map(|q| q.phase == Phase::Scrolling);
        *s = crate::scroll::list(name, *area, most, over).wheel(by).held(held).show(ui, *s);
    }
    let Some(q) = press.as_mut() else { return };
    ui.ctx().request_repaint();
    let p = at.unwrap_or(q.start);
    if q.phase == Phase::Dragging {
        // the list under the pointer, the pointer from its first row's top
        let over = areas.iter().position(|a| a.contains(p));
        let y = over.and_then(|k| Some(p.y - areas.get(k)?.top() + scroll.get(k)?)).unwrap_or(0.0);
        let list = |k: usize| if k == 1 { HierarchyList::Tree } else { HierarchyList::All };
        let was: Option<HierarchyHover> = view.as_ref().map(|v| v.hover);
        *view = Some(session.hierarchy_drag(q.id, list(q.list), over.map(list), y, was));
    }
    if down {
        return;
    }
    if q.phase == Phase::Dragging
        && let Some(drop) = view.as_ref().and_then(|v| v.hover.drop)
    {
        session.hierarchy_drop(q.id, drop);
    }
    *press = None;
    *view = None;
}

/// A row of either list in `rect`: its ground from its indent (in the tree, the tree's row ground
/// round it), the tree's arrow, and its name.
fn draw_row(p: &Painter, rect: Rect, r: &HierarchyRow, tree: bool, z: &HierarchySizes) {
    let t = theme();
    if tree {
        p.rect_filled(rect, 0, c(t.hierarchy_tree_ground));
    }
    let ground = rect.with_min_x(rect.left() + r.indent);
    p.rect_filled(ground, z.row_radius, c(t.hierarchy_row));
    let ink = c(t.foreground);
    if tree {
        let middle = pos2(ground.left() + z.arrow_x, rect.center().y - z.arrow_rise);
        let arrow = Rect::from_center_size(middle, vec2(z.arrow_box, z.arrow_box));
        icons::draw_on(p, arrow, Icon::HierarchyArrow, ink, c(t.hierarchy_row));
    }
    // the name where the core puts it, ending in an ellipsis where its room runs out
    let mut job = LayoutJob::simple_singleline(r.name.clone(), FontId::proportional(z.name_size), ink);
    job.wrap = TextWrapping::truncate_at_width(r.name_room.max(1.0));
    let galley = p.layout_job(job);
    let top = rect.center().y - galley.size().y / 2.0;
    let name = p.with_clip_rect(ground.intersect(p.clip_rect()));
    name.galley(pos2(rect.left() + r.name_left, top), galley, ink);
}

/// A transform row's one cell from `x0` to `x1` at the row whose top is `y`: the patterned cells'
/// ground, and on it our tree glyph once a tile from the cell's left, at the pattern's alpha.
pub fn transform_cell(p: &Painter, x0: f32, x1: f32, y: f32) {
    let z = hierarchy_sizes();
    let span = Rect::from_min_max(pos2(x0, y), pos2(x1, y + chrome::TIMELINE_ROW - 1.0));
    let ground = c(theme().camera_cell);
    p.rect_filled(span, chrome::CELL_RADIUS, ground);
    let shown = span.intersect(p.clip_rect());
    if z.pattern_width <= 0.0 || !shown.is_positive() {
        return;
    }
    let cell = p.with_clip_rect(shown);
    let glyph = c(theme().foreground).gamma_multiply(z.pattern_alpha);
    let first = ((shown.left() - x0) / z.pattern_width).floor().max(0.0) as u32;
    let last = ((shown.right() - x0) / z.pattern_width).ceil().max(0.0) as u32;
    for k in first..last {
        let tile =
            Rect::from_min_size(pos2(x0 + k as f32 * z.pattern_width, y), vec2(z.pattern_width, z.pattern_height));
        let box_side = chrome::CAMERA_GLYPH_BOX;
        icons::draw_on(
            &cell,
            Rect::from_center_size(tile.center(), vec2(box_side, box_side)),
            Icon::Hierarchy,
            glyph,
            ground,
        );
    }
}
