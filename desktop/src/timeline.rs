//! The timeline in egui: the header with the transport, the frame ruler, the rows (the layer
//! column and the drawings' cells) and the bottom bar. What it shows and what each control does
//! come from the core.

use crate::ui::theme;
use egui::{Align2, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use tooncraft_core::chrome;
use tooncraft_core::pictures::PictureKey;
use tooncraft_core::{LayerList, Session, TimelineInfo};

use crate::icons::Icon;
use crate::reorder::ListArea;
use crate::ui::{Popover, Typed, UiState, c, icon_button, label};

pub fn show(ui: &mut Ui, session: &Session, state: &mut UiState, rect: Rect, tl: &TimelineInfo) {
    let p = ui.painter().clone();
    p.rect_filled(rect, 0, c(theme().background2));
    let header = Rect::from_min_size(rect.min, vec2(rect.width(), chrome::TIMELINE_HEADER));
    header_press(ui, session, state, header, rect, tl);
    header_bar(ui, session, state, header, tl);
    if !tl.expanded {
        // the hierarchy popover points at a button no longer shown
        if state.popover == Some(Popover::Hierarchy) {
            state.popover = None;
        }
        return;
    }
    // with frame markers the ruler is taller: a strip of them over its numbers
    let has_markers = !tl.markers.is_empty();
    let ruler_h = chrome::markers::ruler_height(has_markers);
    let ruler = Rect::from_min_size(pos2(rect.left(), header.bottom()), vec2(rect.width(), ruler_h));
    let numbers_top = ruler.top() + chrome::markers::ruler_numbers_top(has_markers);
    let bottom = Rect::from_min_max(pos2(rect.left(), rect.bottom() - chrome::TIMELINE_BOTTOM), rect.max);
    let rows = Rect::from_min_max(pos2(rect.left(), ruler.bottom()), pos2(rect.right(), bottom.top()));
    let cells = Rect::from_min_max(pos2(rect.left() + chrome::LAYER_COLUMN, rows.top()), rows.max);
    p.rect_filled(cells, 0, c(theme().background0));

    // a pinch over the cells (the trackpad's, or ctrl and the wheel) changes the clip's frame
    // width about the pointer, as two fingers do on a tablet
    let pinch_area = Rect::from_min_max(pos2(cells.left(), ruler.top()), cells.max);
    let (zoom, hover, now) = ui.input(|i| (i.zoom_delta(), i.pointer.hover_pos(), i.time));
    let mut pinched = None;
    // an open menu's or popover's card over the timeline takes its own wheel, pinch and presses
    let over_card = crate::menu_guard::over_card(ui);
    if !over_card && ui.rect_contains_pointer(pinch_area) && zoom != 1.0 && zoom.is_finite() {
        if state.timeline_pinch.is_none() && session.timeline_pinch_begin() {
            state.timeline_pinch = Some(1.0);
        }
        if let Some(scale) = state.timeline_pinch.as_mut() {
            *scale *= zoom;
            let x = hover.map_or(0.0, |p| p.x - cells.left());
            state.timeline_scroll = session.timeline_pinch(*scale, x, state.timeline_scroll, now);
            state.timeline_scroll = chrome::timeline_scroll_kept(
                state.timeline_scroll,
                session.timeline_frame_width(),
                tl.length,
                cells.width(),
            );
            pinched = Some(TimelineInfo { frame_width: session.timeline_frame_width(), ..tl.clone() });
        }
    } else if state.timeline_pinch.take().is_some() {
        session.timeline_pinch_end();
    }
    // drawn at the width the pinch gave this frame
    let tl = pinched.as_ref().unwrap_or(tl);
    // The companion panel's eye is a presentation filter only. Keep the source TimelineInfo
    // intact for core coordinates and operations; the display copy omits those rows and key lanes.
    let source_tl = tl;
    let mut display_tl = (*source_tl).clone();
    display_tl.rows.retain(|row| !state.timeline_hidden_tracks.contains(&row.id));
    let tl = &display_tl;
    // keyframe mode: the property rows of each row whose properties show (the selected one's, or
    // every row's), under it, pushing the rows below down
    let keys = if tl.keyframe_mode { session.key_rows() } else { Vec::new() };
    // the lines under row `i` (the paper's after the last)
    let lines_under = |i: usize| tl.rows.get(i).map_or(tl.paper_key_lines, |r| r.key_lines);
    let lines: u32 = (0..=tl.rows.len()).map(lines_under).sum();
    // the rows (the paper's too) scroll up and down once they don't fit
    let row_count = tl.rows.len() as u32 + 1;
    let rows_most = chrome::rows_scroll(f32::MAX, row_count, lines, rows.height());
    // under the wheel: over the rows, up and down while they overflow; else the cells sideways
    let scroll_area = Rect::from_min_max(pos2(cells.left(), ruler.top()), cells.max);
    let d = ui.input(|i| i.smooth_scroll_delta);
    // (or a finger's press on the layer column moved up or down before the hold lifts its row)
    if !state.animation_tracks_dragging {
        state.timeline_vscroll -= crate::reorder::scrolled_by(ui, session, state, LayerList::Rows);
    }
    // every scroll of the frames stops at the content's end: the scene's frames (or those in view)
    // and room for 40 more (the core's reach)
    let kept = |v: f32| chrome::timeline_scroll_kept(v, tl.frame_width, tl.length, cells.width());
    if over_card {
        state.timeline_scroll = kept(state.timeline_scroll);
    } else if rows_most > 0.0 && ui.rect_contains_pointer(rows) {
        state.timeline_vscroll -= d.y;
        state.timeline_scroll = kept(state.timeline_scroll - d.x);
    } else if ui.rect_contains_pointer(scroll_area) {
        state.timeline_scroll = kept(state.timeline_scroll - d.x - d.y);
    } else {
        state.timeline_scroll = kept(state.timeline_scroll);
    }
    // the current frame changed (stepped, the start or end button, played) or the timeline first
    // shows: the frames go where they keep it in view (paged once it is wholly out)
    if state.timeline_followed != Some(tl.frame) {
        let first = state.timeline_followed.is_none();
        state.timeline_scroll =
            chrome::timeline_follow(tl.frame, tl.frame_width, state.timeline_scroll, cells.width(), tl.length, first);
        state.timeline_followed = Some(tl.frame);
    }
    // (a row's drag held near the rows' top or bottom scrolls them: they follow)
    if !state.animation_tracks_dragging
        && let Some(s) = crate::reorder::drag_scrolled(ui, session, LayerList::Rows)
    {
        state.timeline_vscroll = s;
    }
    state.timeline_vscroll = chrome::rows_scroll(state.timeline_vscroll, row_count, lines, rows.height());
    let vs = state.timeline_vscroll;
    // the first row's top, scrolled
    let top0 = rows.top() - vs;
    // the scene's own frame width
    let fw = tl.frame_width;
    let scroll = state.timeline_scroll;
    let x_of = |frame: u32| cells.left() + chrome::frame_x(frame, fw, scroll);
    // each row's top: the rows above it and their property rows
    let tops: Vec<f32> = (0..=tl.rows.len())
        .scan(0.0, |y, i| {
            let top = *y;
            *y += chrome::TIMELINE_ROW + lines_under(i) as f32 * chrome::KEY_ROW;
            Some(top)
        })
        .collect();
    let y_of = |i: usize| top0 + tops.get(i).copied().unwrap_or(0.0);
    // Map compressed display-row coordinates to the original core timeline, and back for
    // transient drags/selections returned by the core.
    let source_lines_under = |i: usize| source_tl.rows.get(i).map_or(source_tl.paper_key_lines, |r| r.key_lines);
    let source_tops: Vec<f32> = (0..=source_tl.rows.len())
        .scan(0.0, |y, i| {
            let top = *y;
            *y += chrome::TIMELINE_ROW + source_lines_under(i) as f32 * chrome::KEY_ROW;
            Some(top)
        })
        .collect();
    let map_display_y = |y: f32| {
        let display_index = tops.iter().rposition(|top| y >= *top).unwrap_or(0).min(tl.rows.len());
        let source_index = if let Some(row) = tl.rows.get(display_index) {
            source_tl.rows.iter().position(|source| source.id == row.id).unwrap_or(source_tl.rows.len())
        } else {
            source_tl.rows.len()
        };
        source_tops.get(source_index).copied().unwrap_or(0.0) + (y - tops.get(display_index).copied().unwrap_or(0.0))
    };
    let map_source_y = |y: f32| {
        let source_index = source_tops.iter().rposition(|top| y >= *top).unwrap_or(0).min(source_tl.rows.len());
        let source_top = source_tops.get(source_index).copied().unwrap_or(0.0);
        let display_index = if let Some(row) = source_tl.rows.get(source_index) {
            tl.rows.iter().position(|shown| shown.id == row.id).unwrap_or(tl.rows.len())
        } else {
            tl.rows.len()
        };
        tops.get(display_index).copied().unwrap_or(0.0) + (y - source_top)
    };
    let clip = p.with_clip_rect(Rect::from_min_max(pos2(cells.left(), ruler.top()), cells.max));

    // the loop's band over the numbers while it is on, behind them and the play cursor
    if tl.looping {
        let b = chrome::markers::loop_band(tl.loop_first, tl.loop_last, fw, scroll, has_markers);
        let band = Rect::from_min_size(pos2(cells.left() + b.x, ruler.top() + b.y), vec2(b.width, b.height));
        clip.rect_filled(band, 0, c(theme().loop_highlight));
    }
    // the ruler: the markers' strip over it, numbers centred in their cells, ticks at the
    // boundaries, the current frame's tab
    crate::markers::ruler(ui, session, state, tl, cells, ruler, numbers_top, fw, scroll);
    // ticks (one band where they run together), the numbers the core says (whole seconds on
    // narrow frames, cut to their room), and the current frame's tab with its own number
    let marks = chrome::ruler_marks(fw, tl.fps, scroll, cells.width());
    if marks.band {
        clip.rect_filled(
            Rect::from_min_max(pos2(cells.left(), ruler.bottom() - 10.0), pos2(cells.right(), ruler.bottom())),
            0,
            c(theme().tick),
        );
    }
    for &f in &marks.ticks {
        // the current frame's tab covers its own tick and the next frame's
        if f == tl.frame || f == tl.frame.saturating_add(1) {
            continue;
        }
        let x = x_of(f);
        let strong = (f - 1) % 4 == 0;
        clip.rect_filled(
            Rect::from_min_max(pos2(x - 1.0, ruler.bottom() - 10.0), pos2(x + 1.0, ruler.bottom())),
            1,
            c(if strong { theme().tick_strong } else { theme().tick }),
        );
    }
    let centre = |f: u32| pos2(x_of(f) + fw / 2.0, numbers_top + 15.0);
    // the current frame's number, on its tab: the others keep clear of it
    let current = clip.layout_no_wrap(tl.frame.to_string(), crate::ui::semibold(14.0), c(theme().background2));
    let current_at = centre(tl.frame) - current.size() / 2.0;
    let kept_clear = Rect::from_min_size(current_at, current.size()).expand2(vec2(chrome::LABEL_GAP / 2.0, 0.0));
    for &f in marks.labels.iter().filter(|&&f| f != tl.frame) {
        let mut job =
            egui::text::LayoutJob::simple_singleline(f.to_string(), egui::FontId::proportional(14.0), c(theme().icon));
        job.wrap = egui::text::TextWrapping::truncate_at_width(marks.label_room.max(1.0));
        let galley = clip.layout_job(job);
        let at = centre(f) - galley.size() / 2.0;
        if Rect::from_min_size(at, galley.size()).intersects(kept_clear) {
            continue;
        }
        clip.galley(at, galley, c(theme().icon));
    }
    let col = chrome::current_frame_box(x_of(tl.frame), fw, numbers_top);
    if col.x < cells.right() && col.right() > cells.left() {
        let tab = Rect::from_min_max(pos2(col.x, numbers_top), pos2(col.right(), ruler.bottom() + 2.0));
        clip.rect_filled(tab, egui::CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 }, c(theme().accent1));
        clip.galley(current_at, current, c(theme().background2));
    }

    // the rows: the layers, then the paper's. Their headers go where a drag puts them; a press held
    // on one lifts it to drag it elsewhere
    let n = tl.rows.len();
    let area = ListArea {
        list: LayerList::Rows,
        origin: pos2(rect.left(), top0),
        width: chrome::LAYER_COLUMN,
        visible: rows.height(),
        scrolled: vs,
    };
    let view = if state.animation_tracks_dragging { None } else { area.view(ui, session) };
    let header_at = |i: usize| {
        let top = area.top(view.as_ref(), i, y_of(i) - top0);
        Rect::from_min_size(pos2(rect.left(), top), vec2(chrome::LAYER_COLUMN, chrome::TIMELINE_ROW))
    };
    // a row's cell: its header, and in keyframe mode its property labels under it
    let below = |i: usize| lines_under(i) as f32 * chrome::KEY_ROW;
    let headers: Vec<Option<Rect>> =
        (0..n).map(|i| Some(header_at(i)).filter(|r| r.top() < rows.bottom() && r.bottom() > rows.top())).collect();
    let deepest = tl.rows.iter().map(|r| r.depth).max().unwrap_or(0);
    let indent = |i: usize| tl.rows.get(i).map_or(0.0, |r| chrome::list_indent(r.depth, deepest, chrome::LAYER_COLUMN));
    // the eyes and the groups' triangles are buttons of their own (not on a row with its actions
    // out: a press there is on them), and a row being renamed is a text field
    let out = crate::reorder::rows_out(ui, session, LayerList::Rows);
    let mut blocked: Vec<Rect> = Vec::new();
    for (i, header) in headers.iter().enumerate() {
        let Some(h) = header.filter(|_| !out.contains(&i)) else { continue };
        blocked.push(eye_rect(h));
        if tl.rows.get(i).is_some_and(|r| r.group) {
            blocked.push(crate::layers::disclosure_rect(h, indent(i)));
        }
    }
    if let Some((r, _)) = &state.renaming_row
        && let Some(Some(rect)) = tl.rows.iter().position(|row| row.index as usize == *r).and_then(|k| headers.get(k))
    {
        blocked.push(*rect);
    }
    // (only what shows of a row takes a press)
    let pressable: Vec<Option<Rect>> = headers.iter().map(|h| h.map(|r| r.intersect(rows))).collect();
    if !state.animation_tracks_dragging
        && state.timeline_hidden_tracks.is_empty()
        && let Some(i) = area.input(ui, session, state, &pressable, &blocked)
        && let Some(row) = tl.rows.get(i)
    {
        // a tap on the selected row opens its menu
        if row.selected {
            let at = header_at(i);
            state.popover = Some(Popover::RowMenu);
            state.menu_row = row.index as usize;
            state.popover_anchor = pos2(at.left() + 110.0, at.top());
        } else {
            session.select_layer(row.index);
        }
    } else if !state.animation_tracks_dragging && !state.timeline_hidden_tracks.is_empty() {
        // With display-only hidden rows, the companion panel owns reordering. Keep ordinary
        // timeline row selection and menus working here without sending compressed indices to
        // the core's full Rows list.
        for (i, header) in headers.iter().enumerate() {
            let Some(header) = header else { continue };
            let Some(row) = tl.rows.get(i) else { continue };
            let hit = header.intersect(rows);
            if hit.height() <= 0.0
                || out.contains(&i)
                || state.renaming_row.as_ref().is_some_and(|(index, _)| *index == row.index as usize)
            {
                continue;
            }
            let response = ui.interact(hit, ui.scope_id().with(("filtered timeline row", row.id)), Sense::click());
            if response.clicked()
                && let Some(pointer) = response.interact_pointer_pos()
            {
                if blocked.iter().any(|rect| rect.contains(pointer)) {
                    continue;
                }
                if row.selected {
                    state.popover = Some(Popover::RowMenu);
                    state.menu_row = row.index as usize;
                    state.popover_anchor = pos2(header.left() + 110.0, header.top());
                } else {
                    session.select_layer(row.index);
                }
            }
        }
    }
    // the paper's header: a tap selects the paper's row, a second opens its menu (it can't be
    // lifted; its eye is a button of its own; a name being typed takes its own presses)
    let paper_header = header_at(n);
    let paper_press = paper_header.intersect(rows);
    let renaming_paper = state.renaming_row.as_ref().is_some_and(|(k, _)| *k == tl.paper_index as usize);
    if paper_press.height() > 0.0 && !renaming_paper {
        let r = ui.interact(paper_press, ui.scope_id().with("paper header"), Sense::click());
        if r.clicked() && r.interact_pointer_pos().is_none_or(|p| !eye_rect(paper_header).contains(p)) {
            if tl.paper_selected {
                state.popover = Some(Popover::RowMenu);
                state.menu_row = tl.paper_index as usize;
                state.popover_anchor = pos2(paper_header.left() + 110.0, paper_header.top());
            } else {
                session.select_paper();
            }
        }
    }
    let riding = |i: usize| view.as_ref().is_some_and(|v| v.riding.contains(&(i as u32)));
    // the column keeps its rows inside it as they slide
    let column = p.with_clip_rect(Rect::from_min_max(
        pos2(rect.left(), rows.top()),
        pos2(rect.left() + chrome::LAYER_COLUMN, rows.bottom()),
    ));
    let swipe = crate::reorder::swipe_views(ui, session);
    for i in 0..=n {
        let hr = header_at(i);
        if hr.top() >= rows.bottom() || hr.bottom() + below(i) <= rows.top() || riding(i) {
            continue;
        }
        let cell = Rect::from_min_size(hr.min, vec2(hr.width(), hr.height() + below(i)));
        match view.as_ref().filter(|v| v.index as usize == i) {
            // its place stays empty while its picture is dragged
            Some(v) if !v.in_place => {}
            Some(v) if v.scale != 1.0 => {
                let lifted = area.lifted(ui, cell, v.scale);
                row_cell(ui, &lifted, session, state, i, tl, &keys, cell, indent(i), false);
            }
            // swiped: the row moved right over the strip behind it
            Some(v) if v.swipe > 0.0 => {
                let header = Rect::from_min_size(hr.min, vec2(hr.width(), chrome::TIMELINE_ROW));
                crate::reorder::swipe_strip(&column, header.with_min_x(header.left() + indent(i)), v.swipe);
                let moved = cell.translate(vec2(v.swipe, 0.0));
                row_cell(ui, &column, session, state, i, tl, &keys, moved, indent(i), false);
            }
            _ => {
                // swiped left (or with its actions out): moved left off the actions it uncovers
                let list = tooncraft_core::LayerList::Rows;
                let (shift, actions) = crate::reorder::shift_of(view.as_ref(), &swipe, list, i);
                if shift < 0.0 {
                    let header = Rect::from_min_size(hr.min, vec2(hr.width(), chrome::TIMELINE_ROW));
                    crate::reorder::action_strip(&column, header, shift, &actions);
                    let moved = cell.translate(vec2(shift, 0.0));
                    row_cell(ui, &column, session, state, i, tl, &keys, moved, indent(i), false);
                } else {
                    row_cell(ui, &column, session, state, i, tl, &keys, cell, indent(i), true)
                }
            }
        }
    }
    if let Some(v) = &view
        && let Some((cell, painter)) = area.preview(ui, v)
    {
        let i = v.index as usize;
        row_cell(ui, &painter, session, state, i, tl, &keys, cell, indent(i), false);
        crate::reorder::count_badge(
            &painter,
            Rect::from_min_size(cell.min, vec2(cell.width(), chrome::TIMELINE_ROW)),
            v.count,
        );
    }
    // the grid's presses go to the core, the grips' too (it says what a press on one does); the
    // selected drawings (and a selected group of rows' cell) are drawn with their grips: each its
    // row, id, first frame and length
    let selected_cells: Vec<(usize, Grip)> = tl
        .rows
        .iter()
        .enumerate()
        .flat_map(|(i, r)| {
            let group = r.group_selected.then(|| {
                let end = if r.span_end == 0 { tl.length } else { r.span_end }.max(r.span_start);
                (i, Grip { id: r.id, start: r.span_start, length: end - r.span_start + 1, group: true })
            });
            let cells = r.cells.iter().filter(|c| c.selected || c.secondary);
            cells.map(move |c| (i, Grip { id: c.id, start: c.start, length: c.length, group: false })).chain(group)
        })
        .collect();
    let cell_rect = |i: usize, start: u32, length: u32| {
        Rect::from_min_size(pos2(x_of(start), y_of(i)), vec2(chrome::cell_width(length, fw), chrome::TIMELINE_ROW))
    };
    // each end's handle and a little round it (the core's, as drawn: not grown for a finger), where
    // a group cell's grip mark is drawn
    let grips = |d: Rect| {
        let hits = chrome::grip_hits(d.left(), d.width(), d.top(), 1.0);
        let rect = |b: Option<&tooncraft_core::alert::Bounds>| {
            b.map_or(Rect::NOTHING, |b| Rect::from_min_size(pos2(b.x, b.y), vec2(b.width, b.height)))
        };
        [rect(hits.first()), rect(hits.get(1))]
    };
    let grid = Rect::from_min_max(pos2(cells.left(), rows.top()), cells.max);
    let window = tooncraft_core::GridWindow { left: scroll, width: grid.width(), height: grid.height() };
    let view = grid_input(ui, session, state, grid, fw, window, rows_most, &map_display_y);
    let hidden = |id: u64| view.as_ref().is_some_and(|v| v.hidden.contains(&id));
    // the cells inside the rows' part (scrolled under the ruler, none over it)
    let clip = p.with_clip_rect(cells);
    for i in 0..=n {
        let y = y_of(i);
        if y >= rows.bottom() {
            break;
        }
        if y + chrome::TIMELINE_ROW + below(i) <= rows.top() {
            continue;
        }
        // the cells
        match tl.rows.get(i) {
            Some(r) if r.camera => camera_cell(&clip, x_of(1), x_of(tl.length + 1) - 1.0, y, fw),
            Some(r) if r.transform_layer => {
                crate::hierarchy::transform_cell(&clip, x_of(1), x_of(tl.length + 1) - 1.0, y)
            }
            Some(r) if r.video => crate::media::video_cell(&clip, x_of(1), x_of(tl.length + 1) - 1.0, y),
            Some(r) if r.sound => {
                for cell in r.cells.iter().filter(|c| !hidden(c.id)) {
                    let w = chrome::cell_width(cell.length, fw);
                    crate::audio_ui::sound_cell(session, &clip, cell.id, pos2(x_of(cell.start), y), w, cells);
                }
            }
            Some(r) if r.group => {
                // a group's one cell, over its frames (the scene's whole length unless bounded)
                let end = if r.span_end == 0 { tl.length } else { r.span_end };
                if !hidden(r.id) {
                    let (x0, x1) = (x_of(r.span_start), x_of(end.max(r.span_start) + 1) - 1.0);
                    group_cell(&clip, x0, x1, y);
                    group_pictures(ui, session, state, &clip, r, x0, x1, y, fw, tl.length);
                }
            }
            Some(r) => {
                for cell in r.cells.iter().filter(|c| !hidden(c.id)) {
                    drawing_cell(ui, session, state, &clip, r.index, cell, pos2(x_of(cell.start), y), cells, fw);
                }
            }
            None => {
                // the paper: one rounded cell the row's height, to the clip's end
                if tl.background_visible {
                    let b = chrome::paper_cell(x_of(1), tl.length, fw, y);
                    let paper = Rect::from_min_size(pos2(b.x, b.y), vec2(b.width, b.height));
                    clip.rect_filled(paper, chrome::CELL_RADIUS, c(tl.paper_colour));
                }
            }
        }
    }

    // a drag's cells: the dragged ones where they would land, those they push where they would go
    for m in view.iter().flat_map(|v| &v.moved) {
        let mut p = clip.clone();
        p.set_opacity(m.alpha);
        let at = pos2(x_of(m.start), top0 + map_source_y(m.top));
        paint_grid_cell(ui, session, state, &p, tl, m, at, cells);
    }

    // the current frame's column (the core's): accent sides down all of it, tinted between them
    // above and below the selected row, whose box is framed
    let col = chrome::current_frame_box(x_of(tl.frame), fw, rows.top());
    let line = chrome::COLUMN_LINE;
    let column = Rect::from_min_max(pos2(col.x, rows.top()), pos2(col.right(), rows.bottom()));
    let inner = column.shrink2(vec2(line, 0.0));
    // the paper's row selected: framed as a row is
    let selected = tl.rows.iter().position(|r| r.selected).or(tl.paper_selected.then_some(n));
    // each block's keys under its row
    let pressed = view.as_ref().and_then(|v| v.key_press);
    let block_top = |block: u32| {
        let i = tl.rows.iter().position(|r| r.index == block).unwrap_or(n);
        y_of(i) + chrome::TIMELINE_ROW
    };
    key_rows(&clip, &block_top, &keys, tl, &x_of, pressed);
    let framed = selected.map(|sel| Rect::from_min_size(pos2(col.x, y_of(sel)), vec2(col.width, chrome::TIMELINE_ROW)));
    let tint = |r: Rect| {
        if r.height() > 0.0 {
            clip.rect_filled(r, 0, crate::ui::shade(theme().frame_shade));
            clip.rect_filled(r, 0, c(theme().accent1).gamma_multiply(0.4));
        }
    };
    match framed {
        Some(b) => {
            tint(Rect::from_min_max(inner.min, pos2(inner.right(), b.top())));
            tint(Rect::from_min_max(pos2(inner.left(), b.bottom()), inner.max));
        }
        None => tint(inner),
    }
    // the selected row's box: square, its sides the column's (the capture's empty frame 1); the
    // paper's row selected is framed round its whole cell instead
    if let Some(b) = framed.filter(|_| !tl.paper_selected) {
        clip.rect_stroke(b, 0, Stroke::new(line, c(theme().accent1)), StrokeKind::Inside);
    }
    for side in [column.with_max_x(column.left() + line), column.with_min_x(column.right() - line)] {
        clip.rect_filled(side, 0, c(theme().accent1));
    }
    if tl.paper_selected {
        let b = chrome::paper_cell(x_of(1), tl.length, fw, y_of(n));
        let paper = Rect::from_min_size(pos2(b.x, b.y), vec2(b.width, b.height));
        clip.rect_stroke(paper, chrome::CELL_RADIUS, Stroke::new(line, c(theme().accent1)), StrokeKind::Inside);
    }
    // the chosen drawing and those selected beside it: the core's marks (an accent outline round
    // the window its picture shows through, both edged dark, and grips on its ends to retime them
    // all together); a selected group of rows' cell: its grips
    for (i, cell) in selected_cells.iter().filter(|(_, c)| !hidden(c.id)) {
        let d = cell_rect(*i, cell.start, cell.length);
        if d.top() >= rows.bottom() || d.bottom() <= rows.top() {
            continue;
        }
        let marks = (!cell.group).then(|| chrome::drawing_marks(d.left(), d.width(), d.top()));
        if let Some(m) = &marks {
            let rect = |b: &tooncraft_core::alert::Bounds| Rect::from_min_size(pos2(b.x, b.y), vec2(b.width, b.height));
            let (outline, window) = (rect(&m.outline), rect(&m.window));
            let outer = (m.radius + m.line / 2.0) as u8;
            // the outline in the accent, then the cell again inside the window's line
            clip.rect_filled(outline, outer, c(theme().accent1));
            let info = tl.rows.get(*i).and_then(|r| r.cells.iter().find(|c| c.id == cell.id).map(|c| (r, c)));
            if let Some((row, info)) = info {
                let inside = clip.with_clip_rect(window.shrink(m.line).intersect(clip.clip_rect()));
                // a sound row's cell shows its waveform again, a drawing's its pictures
                if row.sound {
                    crate::audio_ui::sound_cell(session, &inside, cell.id, d.min, d.width(), cells);
                } else {
                    drawing_cell(ui, session, state, &inside, row.index, info, d.min, cells, fw);
                }
            }
            for r in [outline, window].into_iter().filter(|r| r.width() > m.line) {
                clip.rect_stroke(r, outer, Stroke::new(m.line, c(theme().retime)), StrokeKind::Inside);
            }
            for g in &m.grips {
                clip.rect_filled(rect(g), m.grip_radius as u8, c(theme().retime));
            }
        }
        if marks.is_none() {
            for handle in grips(d) {
                let mark = handle.min + vec2(chrome::GRIP_REACH + chrome::GRIP_INSET, chrome::GRIP_TOP);
                clip.rect_filled(
                    Rect::from_min_size(mark, vec2(chrome::GRIP_WIDTH, chrome::GRIP_HEIGHT)),
                    2,
                    c(theme().retime),
                );
            }
        }
    }

    if let Some(v) = &view {
        let at = |top: f32, start: u32| pos2(x_of(start), top0 + top);
        // the held cell grown in its place
        if let Some(l) = &v.lifted {
            let place = at(map_source_y(l.top), l.start);
            let size = vec2(chrome::cell_width(l.length, fw), chrome::TIMELINE_ROW);
            let centre = (place + size / 2.0).to_vec2();
            let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("lifted cell"));
            ui.ctx().set_transform_layer(layer, egui::emath::TSTransform::new(centre * (1.0 - l.scale), l.scale));
            let p = ui.ctx().layer_painter(layer);
            paint_grid_cell(ui, session, state, &p, tl, l, place, ui.ctx().content_rect());
        }
        // the rectangle selecting drawings, in front of the cells
        if let Some(r) = v.selecting {
            let looks = tooncraft_core::grid_looks();
            clip.rect_filled(
                Rect::from_min_size(
                    pos2(cells.left() + r.x - scroll, top0 + map_source_y(r.y)),
                    vec2(r.width, r.height),
                ),
                looks.box_radius,
                c(theme().accent1).gamma_multiply(looks.box_alpha),
            );
        }
        // the picture following the pointer, over everything
        if let Some(pic) = &v.picture {
            let size = vec2(chrome::cell_width(pic.cell.length, fw), chrome::TIMELINE_ROW);
            let centre = pos2(cells.left() + pic.x - scroll, top0 + map_source_y(pic.y));
            let rect = Rect::from_center_size(centre, size);
            let layer = egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("grid picture"));
            let mut p = ui.ctx().layer_painter(layer);
            p.set_opacity(pic.cell.alpha);
            paint_grid_cell(ui, session, state, &p, tl, &pic.cell, rect.min, ui.ctx().content_rect());
            crate::reorder::count_badge(&p, rect, v.count);
        }
    }

    bottom_bar(ui, session, state, bottom, tl);
}

/// The header of row `i` (the paper's after the last) in `cell`, drawn with `p`, and in keyframe
/// mode its property rows' labels under it (those of `keys` in its block); `live`, its eye, name
/// field and labels work (else it is the lifted row or its picture).
#[allow(clippy::too_many_arguments)]
fn row_cell(
    ui: &mut Ui,
    p: &egui::Painter,
    session: &Session,
    state: &mut UiState,
    i: usize,
    tl: &TimelineInfo,
    keys: &[tooncraft_core::KeyRowInfo],
    cell: Rect,
    indent: f32,
    live: bool,
) {
    let full = Rect::from_min_size(cell.min, vec2(cell.width(), chrome::TIMELINE_ROW));
    let row = tl.rows.get(i);
    let selected = row.map_or(tl.paper_selected, |r| r.selected);
    let under = match () {
        _ if selected => theme().row_selected,
        _ if row.is_some_and(|r| r.secondary) => theme().row_secondary,
        _ => theme().row,
    };
    // the row's rounded box, on the third background, starts past its groups' indent
    let boxed = full.with_min_x(full.left() + indent);
    p.rect_filled(boxed, 0, c(theme().background3));
    p.rect_filled(boxed, chrome::ROW_RADIUS, c(under));
    let row_rect = full.translate(vec2(indent, 0.0));
    let name = row.map_or(tl.paper_name.as_str(), |r| r.name.as_str());
    // (the paper's row renamed at its place after the last)
    let index = row.map_or(tl.paper_index, |r| r.index) as usize;
    let renaming = live && state.renaming_row.as_ref().is_some_and(|(k, _)| *k == index);
    // a row masked by the one under it: the mask's arrow first; a group: its triangle and folder;
    // its name moved along
    let mut shift = 0.0;
    if row.is_some_and(|r| r.clipped) {
        crate::layers::clip_arrow(p, row_rect);
        shift += chrome::CLIP_SHIFT;
    }
    if let Some(r) = row.filter(|r| r.group) {
        let rect = crate::layers::disclosure_rect(row_rect.translate(vec2(shift, 0.0)), 0.0);
        crate::layers::disclosure(p, rect, r.collapsed, under);
        let shown = rect.intersect(p.clip_rect());
        if live && ui.interact(shown, ui.scope_id().with(("fold row", r.index)), Sense::click()).clicked() {
            session.set_group_collapsed(LayerList::Rows, r.index, !r.collapsed);
        }
        shift += chrome::GROUP_SHIFT;
        let folder = Rect::from_min_size(
            pos2(row_rect.left() + 14.0 + shift, row_rect.center().y - chrome::LAYER_THUMB / 2.0),
            vec2(chrome::LAYER_THUMB, chrome::LAYER_THUMB),
        );
        crate::icons::draw_on(p, folder, Icon::ActionGroup, c(crate::ui::ink_on(under)), c(under));
        shift += chrome::LAYER_THUMB + 6.0;
    }
    if renaming {
        let field = Rect::from_min_size(
            pos2(row_rect.left() + 14.0 + shift, row_rect.center().y - 12.0),
            vec2(150.0 - shift - indent, 24.0),
        );
        let mut typed = Typed::Going;
        if let Some((_, text)) = state.renaming_row.as_mut() {
            let edit = ui.put(field, egui::TextEdit::singleline(text).font(egui::FontId::proportional(15.0)));
            typed = crate::ui::typing(ui, &edit, text);
        }
        if typed != Typed::Going
            && let Some((index, text)) = state.renaming_row.take()
            && typed == Typed::Kept
        {
            session.rename_layer(index as u32, text);
        }
    } else {
        let at = pos2(row_rect.left() + 14.0 + shift, row_rect.center().y);
        label(p, at, Align2::LEFT_CENTER, name, 15.0, c(crate::ui::ink_on(under)));
    }
    // the markers and the eye stay at the row's right
    let row_rect = full;
    let visible = row.map_or(tl.background_visible, |r| r.visible);
    let flags =
        row.map_or((tl.paper_locked, false, false, false), |r| (r.locked, r.alpha_lock, r.fill_reference, r.guide));
    crate::layers::markers(p, row_rect, flags, chrome::ROW_EYE_X, visible, selected);
    let eye = eye_rect(row_rect);
    // a sound row's speaker stands where the eye is
    let sound = row.filter(|r| r.sound);
    let icon = match sound {
        Some(r) if r.muted => Icon::SoundOff,
        Some(_) => Icon::SoundOn,
        None if visible => Icon::Eye,
        None => Icon::EyeClosed,
    };
    // the eye (or the speaker) is a quick button in the row's text colour
    if !live {
        crate::icons::draw_on(p, eye, icon, c(crate::ui::ink_on(under)), c(under));
    } else if crate::ui::row_icon_button(ui, p, eye, (icon, crate::ui::ink_on(under), under), &format!("eye {i}"))
        .clicked()
    {
        match (row, sound) {
            (Some(r), Some(_)) => {
                session.set_row_muted(r.index, !r.muted);
            }
            (Some(r), None) => session.set_layer_visible(r.index, !visible),
            _ => session.set_background_visible(!visible),
        }
    }
    // keyframe mode's property labels (a tap picks the row, a second its menu; a swipe to the right
    // puts it among the selected rows or takes it out, the label following), each group's header on
    // the line above its first (a tap selects it with its rows, a second its menu; a swipe puts it
    // alone among the selected or takes it out)
    let now = ui.input(|i| i.time);
    let slide = session.key_label_slide(now);
    if slide.is_some() {
        ui.ctx().request_repaint();
    }
    for (k, key) in keys.iter().enumerate().filter(|(_, key)| key.block as usize == index) {
        let y = row_rect.bottom() + key.line as f32 * chrome::KEY_ROW;
        if let Some(header) = &key.header {
            let top = y - chrome::KEY_ROW;
            p.rect_filled(
                Rect::from_min_size(pos2(cell.left(), top), vec2(chrome::KEY_INSET, chrome::KEY_ROW)),
                0,
                c(theme().key_strip),
            );
            let header_cell = Rect::from_min_max(
                pos2(cell.left() + chrome::KEY_INSET, top),
                pos2(cell.left() + chrome::LAYER_COLUMN, top + chrome::KEY_ROW - 1.0),
            );
            // swiped: the header moved right over the strip behind it
            let shift = slide.filter(|s| s.header && s.row as usize == k).map_or(0.0, |s| s.offset);
            if shift > 0.0 {
                crate::reorder::swipe_strip(p, header_cell, shift);
                p.rect_filled(header_cell.translate(vec2(shift, 0.0)), 4, c(theme().background2));
            }
            if key.header_selected {
                p.rect_filled(header_cell.translate(vec2(shift, 0.0)), 4, c(theme().row_secondary));
            }
            if live {
                key_label_input(ui, session, state, (k, true), header_cell, None);
            }
            p.text(
                pos2(cell.left() + chrome::KEY_LABEL_X + shift, top + chrome::KEY_ROW / 2.0),
                Align2::LEFT_CENTER,
                header,
                crate::ui::semibold(13.0),
                c(theme().key_label),
            );
        }
        p.rect_filled(
            Rect::from_min_size(pos2(cell.left(), y), vec2(chrome::KEY_INSET, chrome::KEY_ROW)),
            0,
            c(theme().key_strip),
        );
        let label_cell = Rect::from_min_max(
            pos2(cell.left() + chrome::KEY_INSET, y),
            pos2(cell.left() + chrome::LAYER_COLUMN, y + chrome::KEY_ROW - 1.0),
        );
        // swiped: the label moved right over the strip behind it
        let shift = slide.filter(|s| !s.header && s.row as usize == k).map_or(0.0, |s| s.offset);
        if shift > 0.0 {
            crate::reorder::swipe_strip(p, label_cell, shift);
        }
        let shown = label_cell.translate(vec2(shift, 0.0));
        p.rect_filled(shown, 4, c(if key.selected { theme().row_selected } else { theme().row }));
        label(
            p,
            pos2(cell.left() + chrome::KEY_LABEL_X + shift, label_cell.center().y),
            Align2::LEFT_CENTER,
            &key.label,
            12.0,
            c(if key.selected { theme().selected_foreground } else { theme().key_label }),
        );
        let cross = Rect::from_min_size(
            pos2(cell.left() + chrome::KEY_CROSS_X, y),
            vec2(chrome::KEY_ROW, chrome::KEY_ROW - 1.0),
        );
        if key.closable {
            crate::icons::draw_on(
                p,
                cross.translate(vec2(shift, 0.0)),
                Icon::Cross,
                c(theme().key_label),
                c(theme().row),
            );
        }
        if live {
            key_label_input(ui, session, state, (k, false), label_cell, key.closable.then_some(cross));
        }
        // the "×" hides the row (over the label's tap)
        if live && key.closable && ui.interact(cross, ui.scope_id().with(("key cross", k)), Sense::click()).clicked() {
            session.hide_key_row(k as u32);
        }
    }
}

/// A press on property row `k`'s label (or, `header`, the header's over it; `cell`, the "×" in
/// `cross` left to its own tap) followed for the core: it goes down there, its moves and its
/// release told. Let go, a tap picks the row or header (on a picked one its menu opens); a swipe to
/// the right puts it among the selected or takes it out.
fn key_label_input(
    ui: &Ui,
    session: &Session,
    state: &mut UiState,
    (k, header): (usize, bool),
    cell: Rect,
    cross: Option<Rect>,
) {
    // the label takes the press (what lies under it doesn't)
    ui.interact(cell, ui.scope_id().with(("key row", k, header)), Sense::click_and_drag());
    let (pressed, down, released, at, now) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.pointer.primary_released(),
            i.pointer.interact_pos(),
            i.time,
        )
    });
    if pressed
        && state.popover.is_none()
        && let Some(p) = at
        && cell.contains(p)
        && ui.rect_contains_pointer(cell)
        && !cross.is_some_and(|x| x.contains(p))
        && (if header {
            session.key_header_press(k as u32, p.x, p.y)
        } else {
            session.key_label_press(k as u32, p.x, p.y)
        })
    {
        state.key_label = Some((k, header));
        ui.ctx().request_repaint();
        return;
    }
    if state.key_label != Some((k, header)) {
        return;
    }
    if let Some(p) = at {
        session.key_label_move(p.x, p.y, now);
    }
    if released || !down {
        state.key_label = None;
        ui.ctx().request_repaint();
        if let tooncraft_core::editor::KeyLabelRelease::Tap { menu: true } = session.key_label_release(now) {
            state.popover = Some(Popover::KeyRowMenu);
            state.popover_anchor = pos2(cell.left() + 110.0, cell.top());
        }
    }
}

/// The eye button's place on a row's header.
fn eye_rect(row: Rect) -> Rect {
    Rect::from_center_size(pos2(row.left() + chrome::ROW_EYE_X + 19.0, row.center().y), vec2(38.0, 38.0))
}

/// Keyframe mode's property rows in the cells, each block's from the top `block_top` gives its
/// timeline row down: each selected row's band over the frames it says (a selected header's on its
/// line), and each key's diamond (the selected ones tinted; the one `pressed` holds down shrunk as
/// it says).
fn key_rows(
    clip: &egui::Painter,
    block_top: &dyn Fn(u32) -> f32,
    keys: &[tooncraft_core::KeyRowInfo],
    tl: &TimelineInfo,
    x_of: &dyn Fn(u32) -> f32,
    pressed: Option<tooncraft_core::KeyPress>,
) {
    let fw = tl.frame_width;
    for (k, row) in keys.iter().enumerate() {
        if row.block != tl.paper_index && !tl.rows.iter().any(|shown| shown.index == row.block) {
            continue;
        }
        let y = block_top(row.block) + row.line as f32 * chrome::KEY_ROW;
        let band = |top: f32| {
            Rect::from_min_size(
                pos2(x_of(row.span_start), top),
                vec2(chrome::cell_width(row.span_length, fw), chrome::KEY_ROW - 1.0),
            )
        };
        // a selected header's band on its line, in the secondary accent
        if row.header_selected {
            clip.rect_filled(band(y - chrome::KEY_ROW), 4, c(theme().row_secondary));
        }
        // a selected row's band over its drawing's frames
        if row.selected {
            clip.rect_filled(band(y), 4, c(theme().accent3));
        }
        for &f in &row.keys {
            let centre = pos2(x_of(f) + (fw - 1.0) / 2.0, y + chrome::KEY_ROW / 2.0);
            let held = pressed.filter(|p| p.row as usize == k && p.frame == f).map_or(1.0, |p| p.scale);
            let r = chrome::KEY_DIAMOND / 2.0 * held;
            let diamond =
                vec![centre + vec2(0.0, -r), centre + vec2(r, 0.0), centre + vec2(0.0, r), centre + vec2(-r, 0.0)];
            if row.picked.contains(&f) {
                clip.add(egui::Shape::convex_polygon(diamond, c(theme().key_picked), Stroke::new(1.5, c(theme().key))));
            } else {
                clip.add(egui::Shape::convex_polygon(
                    diamond,
                    c(theme().key),
                    Stroke::new(1.0, c(theme().background2)),
                ));
            }
        }
    }
}

/// A selected cell's grips: the drawing's (or group of rows') id, its first frame and its length;
/// a group of rows' cell shows its grips alone (no ring).
struct Grip {
    id: u64,
    start: u32,
    length: u32,
    group: bool,
}

/// A group of rows' one cell, from `x0` to `x1` at the row whose top is `y`.
/// The camera's one cell from `x0` to `x1` at the row whose top is `y`, a camera in the middle of
/// each frame (frames `fw` wide).
fn camera_cell(p: &egui::Painter, x0: f32, x1: f32, y: f32, fw: f32) {
    let span = Rect::from_min_max(pos2(x0, y), pos2(x1, y + chrome::TIMELINE_ROW - 1.0));
    p.rect_filled(span, chrome::CELL_RADIUS, c(theme().camera_cell));
    let glyph = c(theme().camera_glyph);
    let shown = p.clip_rect();
    let frames = ((x1 - x0 + 1.0) / fw).round().max(0.0) as u32;
    for k in 0..frames {
        let middle = pos2(x0 + (k as f32 + 0.5) * fw, span.center().y - chrome::CAMERA_GLYPH_RISE);
        let rect = Rect::from_center_size(middle, vec2(chrome::CAMERA_GLYPH_BOX, chrome::CAMERA_GLYPH_BOX));
        if rect.intersects(shown) {
            crate::icons::draw_on(p, rect, Icon::Camera, glyph, c(theme().camera_cell));
        }
    }
}

fn group_cell(p: &egui::Painter, x0: f32, x1: f32, y: f32) {
    let span = Rect::from_min_max(pos2(x0, y), pos2(x1, y + chrome::TIMELINE_ROW - 1.0));
    p.rect_filled(span, chrome::CELL_RADIUS, c(theme().foreground).gamma_multiply(chrome::GROUP_CELL_ALPHA));
}

/// The pictures along group of rows `row`'s cell, from `x0` to `x1` at the row whose top is `y`
/// (frames `fw` wide, the scene `length` frames long): each fitted into its place, centred, cut at
/// the cell's end.
#[allow(clippy::too_many_arguments)]
fn group_pictures(
    ui: &Ui,
    session: &Session,
    state: &mut UiState,
    p: &egui::Painter,
    row: &tooncraft_core::RowInfo,
    x0: f32,
    x1: f32,
    y: f32,
    fw: f32,
    length: u32,
) {
    let cell = Rect::from_min_max(pos2(x0, y), pos2(x1, y + chrome::TIMELINE_ROW - 1.0));
    let version = row.group_version;
    let end = if row.span_end == 0 { length } else { row.span_end };
    let strip = tooncraft_core::group_cell_strip(row.span_start, end, fw, row.group_loop);
    strip_pictures(p, cell, &strip, |frame| {
        state.thumbs.picture(ui, session, PictureKey::Group { row: row.index, frame }, version)
    });
}

/// The timeline's pictures: the core makes them away from this thread (asked for as a cell lacks
/// its picture, the one it had shown meanwhile); kept by what they show, the least recently drawn
/// let go past the core's bound.
#[derive(Default)]
pub struct Pictures {
    kept: std::collections::HashMap<PictureKey, (u64, Option<egui::TextureHandle>, u64)>,
    /// Counts the pictures looked up (when each was last drawn).
    clock: u64,
}

impl Pictures {
    /// Picture `key` at `version` if it has it; else it is asked for, and the one it had (an older
    /// version) shows meanwhile.
    fn picture(&mut self, ui: &Ui, session: &Session, key: PictureKey, version: u64) -> Option<egui::TextureHandle> {
        self.take(ui, session);
        self.clock += 1;
        let clock = self.clock;
        match self.kept.get_mut(&key) {
            Some((made, t, used)) => {
                *used = clock;
                if *made != version {
                    session.want_picture(key, version);
                }
                t.clone()
            }
            None => {
                session.want_picture(key, version);
                None
            }
        }
    }

    /// Keeps the pictures the core made since last time; draws again while more are coming.
    fn take(&mut self, ui: &Ui, session: &Session) {
        for m in session.take_pictures() {
            let name = format!("{:?} {}", m.key, m.version);
            let t = m.picture.as_ref().map(|t| picture_texture(ui, name, t));
            self.clock += 1;
            self.kept.insert(m.key, (m.version, t, self.clock));
        }
        let most = tooncraft_core::pictures::KEPT_PICTURES as usize;
        if self.kept.len() > most {
            // the least recently drawn quarter goes
            let mut used: Vec<u64> = self.kept.values().map(|(_, _, u)| *u).collect();
            used.sort_unstable();
            let cut = used.get(self.kept.len() - most + most / 4).copied().unwrap_or(0);
            self.kept.retain(|_, (_, _, u)| *u > cut);
        }
        if session.pictures_pending() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
        }
    }

    /// Lets every picture go (the screen's scale changed).
    pub fn clear(&mut self) {
        self.kept.clear();
    }
}

/// A picture from the core as a texture.
fn picture_texture(ui: &Ui, name: String, t: &tooncraft_core::Thumbnail) -> egui::TextureHandle {
    let image = egui::ColorImage::from_rgba_premultiplied([t.width as usize, t.height as usize], &t.pixels);
    ui.ctx().load_texture(name, image, egui::TextureOptions::LINEAR)
}

/// The pictures `strip` lays along `cell` (each place from the cell's left, the cell's full
/// height), each `texture` gives for its frame fitted into its place, centred, cut at the cell's
/// end; those off the painter's area are skipped.
fn strip_pictures(
    p: &egui::Painter,
    cell: Rect,
    strip: &[tooncraft_core::StripPicture],
    mut texture: impl FnMut(u32) -> Option<egui::TextureHandle>,
) {
    let p = p.with_clip_rect(cell.intersect(p.clip_rect()));
    for pic in strip {
        let place = Rect::from_min_size(pos2(cell.left() + pic.x, cell.top()), vec2(pic.width, cell.height()));
        if !place.intersects(p.clip_rect()) {
            continue;
        }
        let Some(t) = texture(pic.frame) else { continue };
        let [w, h] = t.size().map(|v| v as f32);
        let fit = tooncraft_core::fit_picture(w, h, place.width(), place.height());
        if let [px, py, pw, ph] = fit.as_slice() {
            let at = Rect::from_min_size(place.min + vec2(*px, *py), vec2(*pw, *ph));
            p.image(t.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
    }
}

/// Drawing `cell` of row `row` with its top left at `at`: one rounded grey cell over its frames,
/// the paper (the checker) under its first picture, and its pictures along it (an empty drawing's
/// paper with nothing on it); nothing when outside `cull`.
#[allow(clippy::too_many_arguments)]
fn drawing_cell(
    ui: &Ui,
    session: &Session,
    state: &mut UiState,
    p: &egui::Painter,
    row: u32,
    cell: &tooncraft_core::CellInfo,
    at: Pos2,
    cull: Rect,
    fw: f32,
) {
    let whole = Rect::from_min_size(at, vec2(chrome::cell_width(cell.length, fw), chrome::TIMELINE_ROW));
    if whole.right() < cull.left() || whole.left() > cull.right() {
        return;
    }
    p.rect_filled(whole, chrome::CELL_RADIUS, c(theme().cell_hold));
    let strip = tooncraft_core::drawing_cell_strip(cell.length, fw, cell.clear, cell.held_from);
    let first = strip.first().map_or(fw - 1.0, |s| s.width).min(whole.width());
    cell_paper(ui, state, p, Rect::from_min_size(at, vec2(first, whole.height())));
    strip_pictures(p, whole, &strip, |frame| {
        state.thumbs.picture(ui, session, PictureKey::Drawing { row, drawing: cell.id, frame }, cell.version)
    });
}

/// The paper under a drawing's first picture over `rect`: the checker, its corners rounded as the
/// cell's.
fn cell_paper(ui: &Ui, state: &mut UiState, p: &egui::Painter, rect: Rect) {
    checker(ui, state, p, rect, chrome::CELL_RADIUS);
}

/// The checker of 5-unit squares (the light one first) over `rect`, its corners `radius` round (at
/// most half its sides): under a drawing's first picture and under a layer's thumbnail.
pub fn checker(ui: &Ui, state: &mut UiState, p: &egui::Painter, rect: Rect, radius: f32) {
    // Settings' Checker Pattern in Thumbnails off: the plain paper
    if !state.checker_thumbnails {
        let radius = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
        p.rect_filled(rect, radius, c(theme().thumbnail_paper));
        return;
    }
    let tile = state.checker_tile.get_or_insert_with(|| {
        let [l, d] = [theme().checker_light, theme().checker_dark].map(c);
        let image = egui::ColorImage::new([2, 2], vec![l, d, d, l]);
        ui.ctx().load_texture("cell paper", image, egui::TextureOptions::NEAREST_REPEAT)
    });
    // one texel a square, two squares a repeat
    let uv = Rect::from_min_size(pos2(0.0, 0.0), rect.size() / 10.0);
    let radius = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    p.add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(tile.id(), uv));
}

/// Picture `t` over `rect`, its corners `radius` round (a layer's thumbnail).
pub fn rounded_picture(p: &egui::Painter, rect: Rect, t: &egui::TextureHandle, radius: f32) {
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    p.add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(t.id(), uv));
}

/// A cell the grid draws away from its place (moved, lifted or following the pointer) with its top
/// left at `at`.
#[allow(clippy::too_many_arguments)]
fn paint_grid_cell(
    ui: &Ui,
    session: &Session,
    state: &mut UiState,
    p: &egui::Painter,
    tl: &TimelineInfo,
    cell: &tooncraft_core::GridCell,
    at: Pos2,
    cull: Rect,
) {
    let fw = tl.frame_width;
    if cell.group {
        let x1 = at.x + chrome::cell_width(cell.length, fw);
        group_cell(p, at.x, x1, at.y);
        // its pictures go with it
        if let Some(row) = tl.rows.iter().find(|r| r.index == cell.row && r.group) {
            group_pictures(ui, session, state, p, row, at.x, x1, at.y, fw, tl.length);
        }
        return;
    }
    let row = tl.rows.iter().find(|r| r.index == cell.row);
    if row.is_some_and(|r| r.sound) {
        let w = chrome::cell_width(cell.length, fw);
        crate::audio_ui::sound_cell(session, p, cell.id, at, w, cull);
        return;
    }
    let info = row.and_then(|r| r.cells.iter().find(|c| c.id == cell.id));
    if let Some(info) = info {
        let info = tooncraft_core::CellInfo { length: cell.length, ..info.clone() };
        drawing_cell(ui, session, state, p, cell.row, &info, at, cull, fw);
    }
}

/// Hands the frames grid's presses to the core: a press inside `grid` (the rows' part of it on the
/// screen) starts one; its moves and let-go follow, and the grid scrolls when the core says so (up
/// and down as far as `rows_most`). A tap may open the drawing menu. Returns what the grid shows
/// now.
#[allow(clippy::too_many_arguments)]
fn grid_input(
    ui: &Ui,
    session: &Session,
    state: &mut UiState,
    grid: Rect,
    fw: f32,
    window: tooncraft_core::GridWindow,
    rows_most: f32,
    map_display_y: &dyn Fn(f32) -> f32,
) -> Option<tooncraft_core::GridView> {
    let (pressed, down, released, at, delta, now, dt) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.pointer.primary_released(),
            i.pointer.interact_pos(),
            i.pointer.delta(),
            i.time,
            i.stable_dt.min(0.1),
        )
    });
    let scroll = state.timeline_scroll;
    let vs = state.timeline_vscroll;
    let local = |p: Pos2| (p.x - grid.left() + scroll, p.y - grid.top() + vs);
    if pressed
        && !state.grid_press
        && state.list_press.is_none()
        && let Some(p) = at
        && grid.contains(p)
        && ui.rect_contains_pointer(grid)
        && !crate::menu_guard::over_card(ui)
    {
        let (x, y) = local(p);
        session.grid_press(x, map_display_y(y), fw, window, now);
        state.grid_press = true;
    }
    if state.grid_press {
        if let Some(p) = at {
            let (x, y) = local(p);
            session.grid_move(x, map_display_y(y), now);
        }
        if released || !down {
            state.grid_press = false;
            if let Some(menu) = session.grid_release(now) {
                // a transform row's cell: its own menu; a property row: the key menu
                state.popover = Some(match menu.cell_menu {
                    Some(row) => {
                        state.menu_row = row as usize;
                        Popover::CellMenu
                    }
                    None if menu.key_menu => Popover::KeyMenu,
                    None => Popover::DrawingMenu,
                });
                state.popover_anchor = pos2(
                    grid.left() + chrome::frame_x(menu.frame, fw, scroll) + (fw - 1.0) / 2.0,
                    grid.top() + menu.y - vs,
                );
            }
        }
    }
    let view = session.grid_view(now)?;
    let most = session.timeline_scroll_most(fw, grid.width());
    let kept = |v: f32| if v.is_finite() { v.clamp(0.0, most) } else { 0.0 };
    if view.scrolling && state.grid_press {
        state.timeline_scroll = kept(state.timeline_scroll - delta.x);
        state.timeline_vscroll = (state.timeline_vscroll - delta.y).clamp(0.0, rows_most.max(0.0));
        session.grid_scrolled(state.timeline_scroll);
    }
    if view.auto_scroll != 0.0 {
        state.timeline_scroll = kept(state.timeline_scroll + view.auto_scroll * dt);
        // (the core measures the press against the part shown)
        session.grid_scrolled(state.timeline_scroll);
    }
    if view.animating || state.grid_press {
        ui.ctx().request_repaint();
    }
    Some(view)
}

/// A press on the header handed to the core, which decides whether it drags the timeline's height:
/// held a tenth of a second beside the buttons, the timeline's top edge follows it (a press on a
/// button is the button's). What the press let go this frame did is kept for the buttons and the
/// tap beside them.
fn header_press(ui: &mut Ui, session: &Session, state: &mut UiState, header: Rect, timeline: Rect, tl: &TimelineInfo) {
    state.header_lift = None;
    let (pressed, released, down, at, time) = ui.input(|i| {
        let p = &i.pointer;
        (p.primary_pressed(), p.primary_released(), p.primary_down(), p.interact_pos(), i.time)
    });
    if pressed
        && let Some(p) = at
        && header.contains(p)
        && ui.ctx().layer_id_at(p).is_none_or(|l| l == ui.layer_id())
        && !crate::menu_guard::over_card(ui)
    {
        // on a button? the header laid as `header_bar` lays it, scrolled as it shows
        let title =
            ui.painter().layout_no_wrap(tl.scene_name.clone(), egui::FontId::proportional(17.0), Color32::WHITE);
        let left_handed = session.appearance().left_handed;
        let x = p.x - header.left() + state.header_scroll;
        let on_button =
            chrome::timeline_header_on_button(x, header.width(), tl.has_effects, title.size().x, left_handed);
        session.timeline_header_down(p.x, p.y, timeline.top(), timeline.bottom(), time, on_button);
        state.header_pressed = true;
        state.header_dragging = false;
    }
    if !state.header_pressed {
        return;
    }
    match at {
        Some(p) if released => {
            // what it did stays for this frame's buttons and tap
            state.header_lift = Some(session.timeline_header_up(p.x, p.y, time));
            state.header_pressed = false;
            state.header_dragging = false;
        }
        Some(p) if down => state.header_dragging |= session.timeline_header_move(p.x, p.y, time),
        // let go where egui didn't see it
        _ => {
            session.timeline_header_cancel();
            state.header_pressed = false;
            state.header_dragging = false;
        }
    }
}

/// A bar `rect` holding things `content` wide: when they don't fit it scrolls sideways, dragged or
/// under the wheel, by `scroll` (kept between none and what overflows); a child of `ui` clipped to
/// the bar, and the scroll.
fn scrolled_bar(ui: &mut Ui, scroll: &mut f32, rect: Rect, content: f32, id: &str) -> (Ui, f32) {
    let most = (content - rect.width()).max(0.0);
    if most > 0.0 {
        let response = ui.interact(rect, ui.scope_id().with(id).with("scroll"), Sense::drag());
        *scroll -= response.drag_delta().x;
        if ui.rect_contains_pointer(rect) && !crate::menu_guard::over_card(ui) {
            let d = ui.input(|i| i.smooth_scroll_delta);
            *scroll -= d.x + d.y;
        }
    }
    *scroll = if scroll.is_finite() { scroll.clamp(0.0, most) } else { 0.0 };
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(rect));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    (child, *scroll)
}

fn header_bar(ui: &mut Ui, session: &Session, state: &mut UiState, header: Rect, tl: &TimelineInfo) {
    // the scene button as wide as its title (as drawn here) and the core's padding
    let title = ui.painter().layout_no_wrap(tl.scene_name.clone(), egui::FontId::proportional(17.0), Color32::WHITE);
    let title_w = title.size().x;
    let scene_w = chrome::scene_button_width(title_w);
    // left-handed, its ends change places
    let left_handed = session.appearance().left_handed;
    let laid = chrome::timeline_header_sided(header.width(), tl.has_effects, title_w, left_handed);
    let xs = laid.xs;
    // too narrow for its buttons, the header scrolls (not while a press drags the height)
    let before = state.header_scroll;
    let (mut bar, off) = scrolled_bar(ui, &mut state.header_scroll, header, laid.content, "header");
    if state.header_dragging {
        state.header_scroll = before;
    }
    let ui = &mut bar;
    // a tap beside the buttons (not a press held to drag): the header's menu, while the timeline
    // has a dragged height; a press that dragged leaves the buttons alone
    let lift = state.header_lift;
    let tapped = ui.interact(header, ui.scope_id().with("header tap"), Sense::click());
    if tapped.clicked()
        && !lift.is_some_and(|l| l.held)
        && let Some(at) = tapped.interact_pointer_pos()
        && session.timeline_header_menu()
    {
        state.popover = Some(Popover::TimelineHeight);
        state.popover_anchor = at;
    }
    let dragged = lift.is_some_and(|l| l.dragged) || state.header_dragging;
    let at = |i: usize, w: f32| {
        Rect::from_min_size(
            pos2(header.left() + xs.get(i).copied().unwrap_or(0.0) - off, header.top()),
            vec2(w, chrome::TIMELINE_HEADER),
        )
    };
    if icon_button(ui, at(0, 50.0), Icon::PreviousFrame, false, true, "previous").clicked() && !dragged {
        session.previous_frame();
    }
    if icon_button(ui, at(1, 50.0), Icon::NextFrame, false, true, "next").clicked() && !dragged {
        session.next_frame();
    }
    // a tap toggles onion skin and the loop; a long press (or the right button) opens their settings
    let onion = at(2, chrome::HEADER_BUTTON);
    // with a neighbour out of its pegs it is lit in the destructive red
    let lit = if tl.onion_pegs { crate::ui::looks().alert_destructive } else { theme().highlight };
    let response = crate::ui::icon_button_lit(ui, onion, Icon::Onion, tl.onion_skin, true, lit, "onion");
    if !dragged && (response.secondary_clicked() || response.long_touched()) {
        state.popover = Some(Popover::Onion);
        state.popover_anchor = pos2(onion.center().x, onion.top());
    } else if response.clicked() && !dragged {
        session.set_onion_skin(!tl.onion_skin);
    }
    let lp = at(3, chrome::HEADER_BUTTON);
    let response = crate::ui::loop_button(ui, lp, tl.looping, "loop");
    if !dragged && (response.secondary_clicked() || response.long_touched()) {
        state.popover = Some(Popover::Loop);
        state.loop_field = None;
        state.popover_anchor = pos2(lp.center().x, lp.top());
    } else if response.clicked() && !dragged {
        session.set_looping(!tl.looping);
    }
    if icon_button(ui, at(4, 50.0), Icon::FastReverse, false, true, "fast reverse").clicked() && !dragged {
        session.fast_reverse();
    }
    if icon_button(ui, at(5, 50.0), if tl.playing { Icon::Pause } else { Icon::Play }, false, true, "play").clicked()
        && !dragged
    {
        session.play_pause();
    }
    if icon_button(ui, at(6, 50.0), Icon::FastForward, false, true, "fast forward").clicked() && !dragged {
        session.fast_forward();
    }
    let p = ui.painter().clone();
    let scene = at(7, scene_w);
    // a title past the button's most is cut (it stays inside the button)
    p.with_clip_rect(scene.intersect(p.clip_rect())).text(
        scene.center(),
        Align2::CENTER_CENTER,
        &tl.scene_name,
        egui::FontId::proportional(17.0),
        c(theme().icon),
    );
    if ui.interact(scene, ui.scope_id().with("scenes"), Sense::click()).clicked() && !dragged {
        state.popover = if state.popover == Some(Popover::Scenes) { None } else { Some(Popover::Scenes) };
        state.popover_anchor = pos2(scene.center().x, scene.top());
    }
    let fps = at(8, chrome::FPS_WIDTH);
    label(&p, fps.center(), Align2::CENTER_CENTER, &format!("{} fps", tl.fps), 16.5, c(theme().icon));
    if ui.interact(fps, ui.scope_id().with("fps"), Sense::click()).clicked() && !dragged {
        state.popover = if state.popover == Some(Popover::Fps) { None } else { Some(Popover::Fps) };
    }
    let eject = at(9, 50.0);
    if icon_button(ui, eject, if tl.expanded { Icon::UnEject } else { Icon::Eject }, false, true, "eject").clicked()
        && !dragged
    {
        session.set_timeline_expanded(!tl.expanded);
    }
    // FX: effects shown or not, once a layer has some (lit only while they show)
    if tl.has_effects {
        let fx = at(10, chrome::FX_WIDTH);
        let response = ui.interact(fx, ui.scope_id().with("fx"), Sense::click());
        if tl.effects_lit {
            crate::ui::highlight(&p, fx);
        }
        let colour = c(if tl.effects_lit { theme().selected_foreground } else { theme().icon });
        p.text(fx.center(), Align2::CENTER_CENTER, "FX", crate::ui::semibold(20.0), colour);
        if response.clicked() && !dragged {
            session.tap_effects();
        }
    }
}

fn bottom_bar(ui: &mut Ui, session: &Session, state: &mut UiState, bar: Rect, tl: &TimelineInfo) {
    let add = Rect::from_min_size(bar.min, vec2(44.0, 44.0));
    if icon_button(ui, add, Icon::Add, false, true, "add layer").clicked() {
        state.popover = Some(Popover::AddRowMenu);
        state.popover_anchor = pos2(bar.left() + 22.0, bar.top());
    }
    // right of the layer column the bar scrolls when its text buttons, at the right end, would
    // run into its icons
    let keys = tl.keyframe_mode && session.key_picked();
    let sound = tl.rows.iter().any(|r| r.selected && r.sound);
    let from_right = if keys {
        chrome::DELETE_KEY_WIDTH + 20.0 + 40.0 + chrome::ADD_KEY_WIDTH
    } else if session.camera_selected() || session.video_selected() || tl.paper_selected {
        0.0
    } else if sound {
        if session.can_split_sound() { 246.0 } else { 87.0 }
    } else {
        349.0
    };
    let icons_end = chrome::BAR_ICONS_END + if keys { 44.0 } else { 0.0 };
    let fit = chrome::bottom_bar_fit(bar.width(), from_right, icons_end);
    let contents = Rect::from_min_max(pos2(bar.left() + chrome::LAYER_COLUMN, bar.top()), bar.max);
    let (mut child, off) =
        scrolled_bar(ui, &mut state.bar_scroll, contents, fit.content - chrome::LAYER_COLUMN, "bottom bar");
    let ui = &mut child;
    let sq = |x: f32| Rect::from_min_size(pos2(bar.left() + x - off, bar.top()), vec2(44.0, 44.0));
    if icon_button(ui, sq(220.0), Icon::Magnet, tl.magnetic, true, "magnetic").clicked() {
        session.set_magnetic(!tl.magnetic);
    }
    // the Transform Hierarchy popover, pointing at its button where the bar shows it
    let tree = sq(264.0);
    state.hierarchy.button = pos2(tree.center().x, bar.top());
    let open = state.popover == Some(Popover::Hierarchy);
    if icon_button(ui, tree, Icon::Hierarchy, open, true, "hierarchy").clicked() {
        state.popover = if open { None } else { Some(Popover::Hierarchy) };
    }
    if icon_button(ui, sq(308.0), Icon::Keyframe, tl.keyframe_mode, true, "keyframes").clicked() {
        session.set_keyframe_mode(!tl.keyframe_mode);
    }
    let p = ui.painter().clone();
    let right = bar.right() + fit.shift - off;
    // a key picked: the curves and the keyframe buttons
    if keys {
        let curves_open = state.popover == Some(Popover::Easing);
        let curves = sq(chrome::CURVES_X);
        if icon_button(ui, curves, Icon::Curves, curves_open, true, "curves").clicked() {
            // the popover, or (no key to show) the core's alert
            state.popover = if !curves_open && session.open_curves() { Some(Popover::Easing) } else { None };
            state.popover_anchor = pos2(curves.center().x, bar.top());
        }
        let delete = Rect::from_min_size(
            pos2(right - chrome::DELETE_KEY_WIDTH - 20.0, bar.top()),
            vec2(chrome::DELETE_KEY_WIDTH, 44.0),
        );
        let add = Rect::from_min_size(
            pos2(delete.left() - 40.0 - chrome::ADD_KEY_WIDTH, bar.top()),
            vec2(chrome::ADD_KEY_WIDTH, 44.0),
        );
        for (text, r) in [("Add Keyframe", add), ("Delete Keyframe", delete)] {
            label(&p, r.center(), Align2::CENTER_CENTER, text, 16.5, c(theme().icon));
            if ui.interact(r, ui.scope_id().with(text), Sense::click()).clicked() {
                if text == "Add Keyframe" {
                    session.add_keyframe();
                } else {
                    session.delete_keyframe();
                    state.popover = None;
                }
            }
        }
        return;
    }
    // the text buttons sit at the right end (none while the camera or the paper is selected: they
    // have no drawings)
    if session.camera_selected() || session.video_selected() || tl.paper_selected {
        return;
    }
    // a sound row: Split Audio Clip where Duplicate is, and Extend
    if sound {
        for (text, x, w, size) in
            [("Split Audio Clip", right - 246.0, 130.0, 16.0), ("Extend", right - 87.0, 63.0, 16.0)]
        {
            if text != "Extend" && !session.can_split_sound() {
                continue;
            }
            let r = Rect::from_min_size(pos2(x, bar.top()), vec2(w, 44.0));
            label(&p, r.center(), Align2::CENTER_CENTER, text, size, c(theme().icon));
            if ui.interact(r, ui.scope_id().with(text), Sense::click()).clicked() {
                if text == "Extend" {
                    session.extend_drawing();
                } else {
                    session.split_sound();
                }
            }
        }
        return;
    }
    // the three the same size (the measured capitals 11 high on each)
    for (text, x, w, size) in [
        ("Add Drawing", right - 349.0, 106.0, 16.0),
        ("Duplicate", right - 206.0, 82.0, 16.0),
        ("Extend", right - 87.0, 63.0, 16.0),
    ] {
        let r = Rect::from_min_size(pos2(x, bar.top()), vec2(w, 44.0));
        label(&p, r.center(), Align2::CENTER_CENTER, text, size, c(theme().icon));
        if ui.interact(r, ui.scope_id().with(text), Sense::click()).clicked() {
            match text {
                "Add Drawing" => session.add_drawing(),
                "Duplicate" => session.duplicate_drawing(),
                _ => session.extend_drawing(),
            }
        }
    }
}
