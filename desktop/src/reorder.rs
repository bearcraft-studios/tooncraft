//! Pressing, holding and dragging a row of the Layers panel or the timeline's layer column: the
//! pointer handed to the core, and the painters the lifted row and its picture are drawn with. Where
//! the rows show and what a drop does are the core's.

use egui::emath::TSTransform;
use egui::{Align2, LayerId, Order, Painter, Pos2, Rect, Ui, pos2, vec2};
use tooncraft_core::editor::{SwipeButton, SwipeView};
use tooncraft_core::{LayerList, ListDragView, Session, list_looks};

use crate::ui::UiState;

/// The strip a swiped row uncovers: from the row's left as far as it moved.
pub fn swipe_strip(p: &Painter, row: Rect, swipe: f32) {
    let strip = Rect::from_min_size(row.min, vec2(swipe, row.height()));
    p.rect_filled(strip, 0, crate::ui::c(crate::ui::theme().background3));
}

/// The actions a row swiped `offset` to the left (below 0) uncovers: laid left to right across the
/// strip from its right edge back, each as wide as the strip shared out, white titles on their
/// colours.
pub fn action_strip(p: &Painter, row: Rect, offset: f32, buttons: &[SwipeButton]) {
    if offset >= 0.0 || buttons.is_empty() {
        return;
    }
    let width = -offset / buttons.len() as f32;
    let l = list_looks();
    for (k, b) in buttons.iter().enumerate() {
        let cell =
            Rect::from_min_size(pos2(row.right() + offset + k as f32 * width, row.top()), vec2(width, row.height()));
        p.rect_filled(cell, 0, crate::ui::c(b.colour).gamma_multiply(b.alpha));
        if width > 8.0 {
            let clipped = p.with_clip_rect(cell.intersect(p.clip_rect()));
            clipped.text(
                cell.center(),
                Align2::CENTER_CENTER,
                &b.title,
                crate::ui::semibold(l.swipe_title),
                egui::Color32::WHITE,
            );
        }
    }
}

/// How far row `index` of `list` shows to the right (left below 0), and the actions uncovered:
/// swiped while pressed, or with its actions out.
pub fn shift_of(
    view: Option<&ListDragView>,
    swipes: &[SwipeView],
    list: LayerList,
    index: usize,
) -> (f32, Vec<SwipeButton>) {
    if let Some(v) = view.filter(|v| v.list == list && v.index as usize == index && v.swipe != 0.0) {
        return (v.swipe, v.actions.clone());
    }
    match swipes.iter().find(|s| s.list == list && s.index as usize == index) {
        Some(s) => (s.offset, s.buttons.clone()),
        None => (0.0, Vec::new()),
    }
}

/// The rows with their actions out (or going back), drawn again while one moves.
pub fn swipe_views(ui: &Ui, session: &Session) -> Vec<SwipeView> {
    let now = ui.input(|i| i.time);
    let views = session.swipe_views(now);
    if views.iter().any(|v| v.animating) {
        ui.ctx().request_repaint();
    }
    views
}

/// How far down the pointer moved this frame while a press on a row of `list` scrolls it (a
/// finger's moved off up or down before the hold lifted the row: the core's `list_scrolling`); 0
/// otherwise.
pub fn scrolled_by(ui: &Ui, session: &Session, state: &UiState, list: LayerList) -> f32 {
    if state.list_press.is_some_and(|(l, _)| l == list) && session.list_scrolling() {
        ui.input(|i| i.pointer.delta().y)
    } else {
        0.0
    }
}

/// How far a drag in `list` has scrolled it (held near the top or bottom of the list's part on
/// the screen): the list shows that scroll, and keeps it after; none while its own scroll stands.
pub fn drag_scrolled(ui: &Ui, session: &Session, list: LayerList) -> Option<f32> {
    let now = ui.input(|i| i.time);
    session.list_drag(now).filter(|v| v.list == list).and_then(|v| v.scrolled)
}

/// The rows of `list` with their actions out (or going back) as the frame starts: what they
/// cover of the row (its eye, a group's triangle) is under the actions, so a press there is theirs.
pub fn rows_out(ui: &Ui, session: &Session, list: LayerList) -> Vec<usize> {
    swipe_views(ui, session).iter().filter(|v| v.list == list).map(|v| v.index as usize).collect()
}

/// The count of rows dragged together, on the top right corner of their picture `rect` (none for
/// one).
pub fn count_badge(p: &Painter, rect: Rect, count: u32) {
    if count < 2 {
        return;
    }
    let l = list_looks();
    let at = pos2(rect.right(), rect.top());
    p.circle_filled(at, l.count_badge / 2.0, crate::ui::c(l.count_fill));
    p.text(
        at,
        Align2::CENTER_CENTER,
        count.to_string(),
        egui::FontId::proportional(l.count_text),
        egui::Color32::WHITE,
    );
}

/// Whether this frame's press is a finger's on a touch screen (not the mouse's, nor a pen's).
fn by_finger(ui: &Ui) -> bool {
    ui.input(|i| {
        i.events.iter().any(|e| {
            matches!(e, egui::Event::Touch { id, phase: egui::TouchPhase::Start, force, .. }
                if !crate::pen::touch_is_pen(id.0, force.is_some()))
        })
    })
}

/// A list of rows that can be dragged: which one, its first row's top left on the screen, its
/// width, the height of its part on the screen and how far it is scrolled.
#[derive(Clone, Copy)]
pub struct ListArea {
    pub list: LayerList,
    pub origin: Pos2,
    pub width: f32,
    pub visible: f32,
    pub scrolled: f32,
}

impl ListArea {
    /// What the list shows now, while one of its rows is pressed or dragged.
    pub fn view(&self, ui: &Ui, session: &Session) -> Option<ListDragView> {
        let now = ui.input(|i| i.time);
        let view = session.list_drag(now).filter(|v| v.list == self.list)?;
        if view.animating {
            ui.ctx().request_repaint();
        }
        Some(view)
    }

    /// Row `index`'s top on the screen: where the drag puts it, else in its place in the list
    /// (`natural`, from the list's top).
    pub fn top(&self, view: Option<&ListDragView>, index: usize, natural: f32) -> f32 {
        self.origin.y + view.and_then(|v| v.tops.get(index)).copied().unwrap_or(natural)
    }

    /// Hands the pointer to the core: a press on one of `rows` (screen rectangles by index, none
    /// for a row that can't be pressed) outside `blocked` starts a hold; moves and the let-go
    /// follow. Returns the row a tap landed on.
    pub fn input(
        &self,
        ui: &Ui,
        session: &Session,
        state: &mut UiState,
        rows: &[Option<Rect>],
        blocked: &[Rect],
    ) -> Option<usize> {
        self.input_mapped(ui, session, state, rows, blocked, self.scrolled, |y| y)
    }

    /// As `input`, mapping the panel's pointer Y into the core list's row geometry.
    pub fn input_mapped(
        &self,
        ui: &Ui,
        session: &Session,
        state: &mut UiState,
        rows: &[Option<Rect>],
        blocked: &[Rect],
        core_scrolled: f32,
        map_y: impl Fn(f32) -> f32,
    ) -> Option<usize> {
        let (pressed, down, released, at, now) = ui.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.primary_released(),
                i.pointer.interact_pos(),
                i.time,
            )
        });
        let local = |p: Pos2| (p.x - self.origin.x, p.y - self.origin.y);
        if pressed
            && state.list_press.is_none()
            && let Some(p) = at
            && !blocked.iter().any(|b| b.contains(p))
            // only the scenes' list lies on a card (its popover's): the timeline's rows and the
            // docked panels' lists (layers, bones, effects) lie on none, so any card or floating
            // window over them takes the press, however much of them it covers (the easing
            // popover with its graph over most of the timeline's rows is no card of theirs)
            && !if self.list == LayerList::Scenes {
                crate::menu_guard::over_card_beside(
                    ui,
                    Rect::from_min_size(self.origin, egui::vec2(self.width, self.visible)),
                )
            } else {
                crate::menu_guard::over_card(ui)
            }
            && let Some(index) =
                rows.iter().position(|r| r.is_some_and(|r| r.contains(p) && ui.rect_contains_pointer(r)))
        {
            let (x, y) = local(p);
            let y = map_y(y);
            // a mouse's (or a pen's) press moved up or down drags its row at once, the wheel being
            // what scrolls the list; a finger's scrolls it first, as on a tablet
            let (list, i, w, v) = (self.list, index as u32, self.width, self.visible);
            let held = if by_finger(ui) {
                session.list_press(list, i, x, y, w, v, core_scrolled, now)
            } else {
                session.list_mouse_press(list, i, x, y, w, v, core_scrolled, now)
            };
            if held {
                state.list_press = Some((self.list, index));
                ui.ctx().request_repaint();
            }
        }
        let (list, index) = state.list_press?;
        if list != self.list {
            return None;
        }
        if let Some(p) = at {
            let (x, y) = local(p);
            session.list_move(x, map_y(y), now);
        }
        if released || !down {
            state.list_press = None;
            ui.ctx().request_repaint();
            return session.list_release(now).then_some(index);
        }
        None
    }

    /// A painter for the held row grown by `scale` about the middle of `row`, over the rest.
    pub fn lifted(&self, ui: &Ui, row: Rect, scale: f32) -> Painter {
        let layer = LayerId::new(Order::Foreground, ui.scope_id().with(("lifted row", self.list as u8)));
        let centre = row.center().to_vec2();
        ui.ctx().set_transform_layer(layer, TSTransform::new(centre * (1.0 - scale), scale));
        ui.ctx().layer_painter(layer)
    }

    /// The picture following the pointer: the rectangle to draw the row in, and a painter showing
    /// it at its opacity (and, shrinking into a group's row, at its size).
    pub fn preview(&self, ui: &Ui, view: &ListDragView) -> Option<(Rect, Painter)> {
        let p = view.preview?;
        let centre = pos2(self.origin.x + p.x, self.origin.y + p.y);
        let k = if self.width > 0.0 { (p.width / self.width).clamp(0.0, 1.0) } else { 1.0 };
        let size = if k > 0.0 { vec2(p.width / k, p.height / k) } else { vec2(p.width, p.height) };
        let rect = Rect::from_center_size(centre, size);
        let layer = LayerId::new(Order::Foreground, ui.scope_id().with(("drag preview", self.list as u8)));
        ui.ctx().set_transform_layer(layer, TSTransform::new(centre.to_vec2() * (1.0 - k), k));
        let mut painter = ui.ctx().layer_painter(layer);
        painter.set_opacity(p.alpha);
        Some((rect, painter))
    }
}
