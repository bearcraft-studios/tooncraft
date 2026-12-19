//! The smudge tool's Liquify in egui: its button in the top bar and its popover (the mode rows,
//! then the Filter, Intensity and Reset rows). What they do is the core's.

use egui::{Align2, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use tooncraft_core::Session;
use tooncraft_core::chrome;

use crate::icons::{self, Icon};
use crate::scroll::ScrollList;
use crate::ui::{UiState, c, medium, semibold, theme};

/// A labelled option's height, and how far below its label's middle it ends.
const LABELLED: f32 = 60.0;
const LABEL_BELOW: f32 = 12.5;

/// The Liquify button's place in a top bar `bar` (none while it doesn't show): before the Size
/// slider, as tall as the other options.
pub fn button_rect(session: &Session, bar: Rect) -> Option<Rect> {
    if !session.liquify_button().shown {
        return None;
    }
    let left = chrome::liquify_option_left(bar.right(), bar.width());
    let width = chrome::more_width(bar.width());
    let height = chrome::OPTION_HEIGHT;
    Some(Rect::from_min_size(pos2(left, bar.center().y - height / 2.0), vec2(width, height)))
}

/// Draws the Liquify button at `r` (lit while Liquify is on), with its label at `label_y` when
/// the options show their labels; a tap turns Liquify on or off.
pub fn button(ui: &mut Ui, session: &Session, state: &mut UiState, r: Rect, label_y: Option<f32>) {
    let on = session.liquify_button().on;
    // with its label the button grows to hold it: 60 tall, down to just under the label
    let lit = match label_y {
        Some(y) => Rect::from_min_max(pos2(r.left(), y + LABEL_BELOW - LABELLED), pos2(r.right(), y + LABEL_BELOW)),
        None => r,
    };
    let response = ui.interact(lit, ui.scope_id().with("liquify"), Sense::click());
    if on {
        ui.painter().rect_filled(lit, chrome::OPTION_RADIUS, c(theme().accent2));
    }
    let under = if on { theme().accent2 } else { theme().background2 };
    icons::draw_on(
        ui.painter(),
        Rect::from_center_size(r.center(), vec2(50.0, 50.0)),
        Icon::Liquify,
        c(theme().foreground),
        c(under),
    );
    if let Some(y) = label_y {
        let looks = chrome::bar_looks(ui.ctx().content_rect().width());
        let font = if looks.label_semibold { semibold(looks.label_size) } else { medium(looks.label_size) };
        ui.painter().text(pos2(r.center().x, y), Align2::CENTER_CENTER, "Liquify", font, c(theme().foreground));
    }
    if response.clicked() {
        session.toggle_liquify();
        // the brush library belongs to the smudge as it was
        if state.popover == Some(crate::ui::Popover::Liquify) || state.popover == Some(crate::ui::Popover::Brushes) {
            state.popover = None;
        }
    }
}

/// The popover beside the tool bar, its arrow toward the smudge tool at `anchor`: its bar with
/// the title, then the mode rows and the card's rows on one ground (scrolled when the popover is
/// shorter than they are). Returns its rect.
pub fn popover(ui: &mut Ui, session: &Session, state: &mut UiState, anchor: Pos2, screen: Rect) -> Rect {
    let l = tooncraft_core::liquify_looks();
    let s = tooncraft_core::brush_sizes();
    let height = tooncraft_core::liquify_popover_height(screen.height());
    let left_handed = session.appearance().left_handed;
    let side = chrome::tool_popover_place(chrome::ToolPopover::Liquify, screen.width(), left_handed);
    let (tip_x, left) = (screen.left() + side.tip_x, screen.left() + side.left);
    let lowest = screen.top() + chrome::TOP_BAR + s.library_top_gap;
    let highest = (screen.bottom() - s.library_bottom_gap - height).max(lowest);
    let top = (anchor.y - height / 2.0).clamp(lowest, highest);
    let card = Rect::from_min_size(pos2(left, top), vec2(l.width, height));
    let ay = crate::ui::within(anchor.y, top + 26.0, card.bottom() - 26.0);
    let modes = session.liquify_modes();
    let rows = session.liquify_card();
    let content = modes.len() as f32 * l.mode_row + rows.rows.iter().map(|r| r.height).sum::<f32>();
    let view = Rect::from_min_max(pos2(left, top + l.bar), pos2(card.right(), card.bottom()));
    egui::Area::new(ui.scope_id().with("liquify popover"))
        .constrain(false)
        .order(egui::Order::Foreground)
        .fixed_pos(pos2(tip_x.min(left), top))
        .show(ui.ctx(), |ui| {
            // the card is this area's, so a press on it finds the popover
            ui.allocate_rect(card, Sense::hover());
            let p = ui.painter().clone();
            let fill = c(theme().background3);
            let edge = Stroke::new(1.0, c(theme().popover_border));
            p.rect_filled(card, CornerRadius::same(l.radius as u8), fill);
            p.rect_stroke(card, CornerRadius::same(l.radius as u8), edge, StrokeKind::Inside);
            crate::ui::side_arrow(&p, card, pos2(tip_x, ay), s.library_arrow_half, side.arrow_right);
            // the Filter row's list pushed in the popover: back to Liquify on its bar, the list
            // under it
            if let Some((row, id, control)) =
                state.choice_page.filter(|(_, _, c)| *c == tooncraft_core::editor::EffectControl::LiquifyFilter)
            {
                filter_page(ui, session, state, (card, view), (row, id, control));
                return;
            }
            let over = ui.rect_contains_pointer(view);
            let scroll = crate::scroll::list(ScrollList::Liquify, view, content - view.height(), over)
                .show(ui, state.liquify_scroll);
            state.liquify_scroll = scroll;
            p.text(
                pos2(left + l.title_x, top + l.bar / 2.0),
                Align2::LEFT_CENTER,
                &l.title,
                semibold(l.title_size),
                c(theme().foreground),
            );
            // the ground under every row
            let y0 = view.top() - scroll;
            let inner = Rect::from_min_max(
                pos2(left + l.section_inset, y0),
                pos2(card.right() - l.section_inset, y0 + content),
            );
            let ground = chrome::over(theme().foreground, 0.05, theme().background3);
            let clip = p.with_clip_rect(view);
            clip.rect_filled(inner, 10, c(ground));
            let mut y = y0;
            for m in &modes {
                let row = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), l.mode_row));
                let b = Rect::from_min_max(
                    pos2(row.left() + l.mode_inset, row.top() + 3.0),
                    pos2(row.right() - l.mode_inset, row.bottom() - 3.0),
                );
                let under = if m.chosen { theme().accent2 } else { ground };
                if m.chosen {
                    clip.rect_filled(b, l.mode_radius, c(theme().accent2));
                }
                let colour = if m.chosen { theme().selected_foreground } else { theme().foreground };
                let ink = chrome::over(colour, 0.9, under);
                let icon = Rect::from_min_size(
                    pos2(b.left(), b.center().y - l.mode_icon / 2.0),
                    vec2(l.mode_icon, l.mode_icon),
                );
                icons::draw_on(&clip, icon, m.icon, c(ink), c(under));
                clip.text(
                    pos2(icon.right(), b.center().y),
                    Align2::LEFT_CENTER,
                    &m.label,
                    semibold(l.mode_label),
                    c(ink),
                );
                let hit = b.intersect(view);
                if hit.height() > 0.0
                    && ui.interact(hit, ui.scope_id().with(("liquify mode", m.mode)), Sense::click()).clicked()
                {
                    session.set_liquify_mode(m.mode);
                }
                y += l.mode_row;
            }
            for spec in &rows.rows {
                let row = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), spec.height));
                if row.intersect(view).height() > 0.0 {
                    ui.scope(|ui| {
                        ui.set_clip_rect(view);
                        crate::effects::setting_row(ui, session, state, row, false, rows.id, spec);
                    });
                }
                y += spec.height;
            }
        });
    card.union(Rect::from_points(&crate::ui::side_arrow_points(
        card,
        pos2(tip_x, ay),
        s.library_arrow_half,
        side.arrow_right,
    )))
}

/// The Filter row's list pushed in the popover `card` (its rows in `view`, under the bar): the bar
/// goes back to Liquify, the list (see `picker_list`) takes a pick at once and stays. It goes back
/// when the row no longer shows.
fn filter_page(
    ui: &mut Ui,
    session: &Session,
    state: &mut UiState,
    (card, view): (Rect, Rect),
    (row, id, control): (bool, u64, tooncraft_core::editor::EffectControl),
) {
    let s = tooncraft_core::brush_sizes();
    let l = tooncraft_core::liquify_looks();
    let p = ui.painter().clone();
    let middle = card.top() + l.bar / 2.0;
    icons::draw_on(
        &p,
        Rect::from_center_size(pos2(card.left() + 21.0, middle), vec2(40.0, 40.0)),
        Icon::Back,
        c(theme().secondary_label),
        c(theme().background3),
    );
    p.text(
        pos2(card.left() + 36.0, middle),
        Align2::LEFT_CENTER,
        &l.title,
        egui::FontId::proportional(s.picker_back_size),
        c(theme().secondary_label),
    );
    let bar = Rect::from_min_max(card.min, pos2(card.right(), card.top() + l.bar));
    if ui.interact(bar, ui.scope_id().with("liquify filter back"), Sense::click()).clicked() {
        state.choice_page = None;
        state.blend_scroll = None;
        return;
    }
    let Some(picker) = session.choice_picker(row, id, control) else {
        state.choice_page = None;
        return;
    };
    let scrolled = (ScrollList::Picker, ui.rect_contains_pointer(view));
    let choices = (picker.groups.as_slice(), picker.chosen);
    let key = ("liquify filter", row);
    let pick = crate::properties::picker_list(ui, scrolled, &mut state.blend_scroll, view, choices, key);
    if let Some(index) = pick {
        session.choose_effect_option(row, id, control, index);
    }
}
