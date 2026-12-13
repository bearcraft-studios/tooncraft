//! Companion panel for animation tracks. Its eye is deliberately display-only: it hides a
//! track's row and keyframe lanes in the main timeline without changing stage visibility or data.

use egui::{Align2, Rect, Sense, Ui, pos2, vec2};
use tooncraft_core::{LayerList, Session, TimelineInfo, chrome};

use crate::icons::Icon;
use crate::reorder::ListArea;
use crate::ui::{Popover, UiState, c, icon_button, label, theme};

pub fn show(ui: &mut Ui, session: &Session, state: &mut UiState, panel: Rect, tl: &TimelineInfo) {
    let p = ui.painter().clone();
    p.rect_filled(panel, 0, c(theme().background1));
    p.text(
        pos2(panel.left() + 15.5, panel.top() + chrome::PANEL_HEADER / 2.0),
        Align2::LEFT_CENTER,
        "Animation Layers",
        crate::ui::semibold(20.5),
        c(theme().panel_title),
    );

    let add = Rect::from_min_size(
        pos2(panel.left() + chrome::PANEL_ADD_X, panel.top()),
        vec2(chrome::BUTTON, chrome::BUTTON),
    );
    if icon_button(ui, add, Icon::Add, false, true, "add animation track").clicked() {
        state.popover = Some(Popover::AddAnimationRowMenu);
        state.panel_popover_source = Some(add);
        state.popover_anchor = add.min;
    }

    let list_top = panel.top() + chrome::PANEL_HEADER;
    let list = Rect::from_min_max(pos2(panel.left(), list_top), panel.max);
    let rows = &tl.rows;
    // The companion panel shows only layer headers; keyframe property lanes belong to the timeline.
    let compact_heights = vec![chrome::TIMELINE_ROW; rows.len()];
    let expanded_heights: Vec<f32> =
        rows.iter().map(|row| chrome::TIMELINE_ROW + row.key_lines as f32 * chrome::KEY_ROW).collect();
    let tops = |heights: &[f32]| {
        heights.iter().scan(0.0, |top, height| {
            let here = *top;
            *top += *height;
            Some(here)
        }).collect::<Vec<f32>>()
    };
    let row_tops = tops(&compact_heights);
    let expanded_tops = tops(&expanded_heights);
    let content: f32 = compact_heights.iter().sum();
    let compact_to_expanded = |y: f32| {
        for i in 0..row_tops.len() {
            if y <= row_tops[i] + chrome::TIMELINE_ROW {
                return expanded_tops[i] + (y - row_tops[i]);
            }
        }
        let expanded_end: f32 = expanded_heights.iter().sum();
        expanded_end + (y - content)
    };
    let expanded_to_compact = |y: f32| {
        if y < 0.0 {
            return y;
        }
        for i in 0..expanded_tops.len() {
            if y <= expanded_tops[i] + expanded_heights[i] {
                return row_tops[i] + (y - expanded_tops[i]).clamp(0.0, chrome::TIMELINE_ROW);
            }
        }
        content + (y - expanded_heights.iter().sum::<f32>())
    };
    let mut scroll = state.animation_tracks_scroll;
    if state.animation_tracks_dragging {
        scroll -= crate::reorder::scrolled_by(ui, session, state, LayerList::Rows);
    }
    if ui.rect_contains_pointer(list) && !crate::menu_guard::over_card(ui) {
        scroll -= ui.input(|i| i.smooth_scroll_delta.y);
    }
    if state.animation_tracks_dragging
        && let Some(s) = crate::reorder::drag_scrolled(ui, session, LayerList::Rows)
    {
        scroll = expanded_to_compact(s);
    }
    let scroll = chrome::scroll_within(scroll, content, list.height().max(0.0));
    state.animation_tracks_scroll = scroll;

    let area = ListArea {
        list: LayerList::Rows,
        origin: pos2(panel.left(), list_top - scroll),
        width: chrome::PANEL_WIDTH,
        visible: list.height().max(0.0),
        scrolled: scroll,
    };
    let mut view = state.animation_tracks_dragging.then(|| area.view(ui, session)).flatten();
    if let Some(v) = view.as_mut() {
        for i in 0..rows.len().min(v.tops.len()) {
            let displacement = v.tops[i] - expanded_tops[i];
            v.tops[i] = row_tops[i] + displacement;
        }
        if let Some(preview) = v.preview.as_mut() {
            preview.y = expanded_to_compact(preview.y);
        }
    }
    if state.animation_tracks_dragging && state.list_press.is_none() && view.is_none() {
        state.animation_tracks_dragging = false;
    }
    let row_at = |i: usize| {
        let top = area.top(view.as_ref(), i, row_tops.get(i).copied().unwrap_or(content));
        Rect::from_min_size(pos2(panel.left(), top), vec2(chrome::PANEL_WIDTH, chrome::TIMELINE_ROW))
    };
    let visible_rows: Vec<Option<Rect>> = rows
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let r = row_at(i).intersect(list);
            (r.height() > 0.0).then_some(r)
        })
        .collect();

    let mut blocked = Vec::new();
    let out = crate::reorder::rows_out(ui, session, LayerList::Rows);
    for (i, row) in rows.iter().enumerate() {
        if !visible_rows.get(i).is_some_and(Option::is_some) {
            continue;
        }
        // Keep the exposed action strip clickable. Like Drawing Layers, only block the eye and
        // disclosure controls while the row is in its normal, unswiped position.
        if !out.contains(&i) {
            if !row.camera && !row.transform_layer && !row.video && !row.sound {
                blocked.push(track_eye_rect(row_at(i)));
            }
            if row.group {
                blocked.push(crate::layers::disclosure_rect(
                    row_at(i),
                    chrome::list_indent(
                        row.depth,
                        rows.iter().map(|r| r.depth).max().unwrap_or(0),
                        chrome::PANEL_WIDTH,
                    ),
                ));
            }
        }
    }
    let pointer_in_list = ui.input(|input| input.pointer.interact_pos()).is_some_and(|at| list.contains(at));
    let owned_press = state.animation_tracks_dragging;
    if owned_press || (pointer_in_list && state.list_press.is_none()) {
        let had_press = state.list_press.is_some();
        let picked = area.input_mapped(
            ui, session, state, &visible_rows, &blocked, compact_to_expanded(scroll), compact_to_expanded,
        );
        if !had_press && state.list_press.is_some() {
            state.animation_tracks_dragging = true;
        }
        if let Some(i) = picked
            && let Some(row) = rows.get(i)
        {
            if row.selected {
                state.menu_row = row.index as usize;
                state.popover = Some(Popover::AnimationRowMenu);
                let source =
                    Rect::from_min_size(pos2(panel.left(), row_at(i).top()), vec2(panel.width(), chrome::TIMELINE_ROW));
                state.panel_popover_source = Some(source);
                state.popover_anchor = source.min;
            } else {
                session.select_layer(row.index);
            }
        }
    }

    let deepest = rows.iter().map(|r| r.depth).max().unwrap_or(0);
    let p = p.with_clip_rect(list.intersect(p.clip_rect()));
    let swipe = crate::reorder::swipe_views(ui, session);
    for (i, row) in rows.iter().enumerate() {
        if !visible_rows.get(i).is_some_and(Option::is_some) {
            continue;
        }
        let rect = row_at(i);
        let (offset, actions) = crate::reorder::shift_of(view.as_ref(), &swipe, LayerList::Rows, i);
        if offset < 0.0 {
            crate::reorder::action_strip(&p, rect, offset, &actions);
        }
        let rect = rect.translate(vec2(offset, 0.0));
        let indent = chrome::list_indent(row.depth, deepest, chrome::PANEL_WIDTH);
        let under = if row.selected {
            theme().row_selected
        } else if row.secondary {
            theme().row_secondary
        } else {
            theme().row
        };
        let boxed = rect.with_min_x(rect.left() + indent);
        p.rect_filled(boxed, 0, c(theme().background3));
        p.rect_filled(boxed, chrome::ROW_RADIUS, c(under));

        let mut shift = 0.0;
        if row.clipped {
            crate::layers::clip_arrow(&p, rect.translate(vec2(indent, 0.0)));
            shift += chrome::CLIP_SHIFT;
        }
        if row.group {
            let disclosure = crate::layers::disclosure_rect(rect.translate(vec2(indent + shift, 0.0)), 0.0);
            crate::layers::disclosure(&p, disclosure, row.collapsed, under);
            if offset == 0.0
                && ui
                    .interact(disclosure, ui.scope_id().with(("animation track group", row.id)), Sense::click())
                    .clicked()
            {
                session.set_group_collapsed(LayerList::Rows, row.index, !row.collapsed);
            }
            shift += chrome::GROUP_SHIFT;
            let folder = Rect::from_min_size(
                pos2(rect.left() + indent + 14.0 + shift, rect.center().y - chrome::LAYER_THUMB / 2.0),
                vec2(chrome::LAYER_THUMB, chrome::LAYER_THUMB),
            );
            crate::icons::draw_on(&p, folder, Icon::ActionGroup, c(crate::ui::ink_on(under)), c(under));
            shift += chrome::LAYER_THUMB + 6.0;
        }
        label(
            &p,
            pos2(rect.left() + indent + 14.0 + shift, rect.center().y),
            Align2::LEFT_CENTER,
            &row.name,
            15.0,
            c(crate::ui::ink_on(under)),
        );

        if !row.camera && !row.transform_layer && !row.video && !row.sound {
            let eye = track_eye_rect(rect);
            let hidden = state.timeline_hidden_tracks.contains(&row.id);
            let icon = if hidden { Icon::EyeClosed } else { Icon::Eye };
            if offset == 0.0
                && crate::ui::row_icon_button(
                    ui,
                    &p,
                    eye,
                    (icon, crate::ui::ink_on(under), under),
                    &format!("timeline-only eye {}", row.id),
                )
                .clicked()
            {
                let descendants: Vec<u64> = if row.group {
                    rows.iter().skip(i + 1).take_while(|child| child.depth > row.depth).map(|child| child.id).collect()
                } else {
                    Vec::new()
                };
                if hidden {
                    state.timeline_hidden_tracks.remove(&row.id);
                    for id in descendants {
                        state.timeline_hidden_tracks.remove(&id);
                    }
                } else {
                    state.timeline_hidden_tracks.insert(row.id);
                    state.timeline_hidden_tracks.extend(descendants);
                }
            }
        }
    }
    if let Some(v) = &view
        && let Some((rect, painter)) = area.preview(ui, v)
        && let Some(row) = rows.get(v.index as usize)
    {
        let under = if row.selected { theme().row_selected } else { theme().row };
        painter.rect_filled(rect, chrome::ROW_RADIUS, c(under));
        label(
            &painter,
            pos2(rect.left() + 14.0, rect.center().y),
            Align2::LEFT_CENTER,
            &row.name,
            15.0,
            c(crate::ui::ink_on(under)),
        );
        crate::reorder::count_badge(&painter, rect, v.count);
    }
}

fn track_eye_rect(row: Rect) -> Rect {
    Rect::from_center_size(pos2(row.right() - 23.0, row.center().y), vec2(38.0, 38.0))
}
