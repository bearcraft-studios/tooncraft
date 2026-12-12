//! The timeline's settings popovers in egui: the onion skin's and the loop's. Their layout is the
//! measured one; their settings are the core's.

use crate::ui::theme;
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use tooncraft_core::{LoopSettings, OnionSettings, Session};

use crate::icons::{self, Icon};
use crate::ui::{Typed, c, popover_card};

/// The segmented control: a track with the chosen segment raised. Returns a newly chosen one.
pub fn segmented(ui: &mut Ui, rect: Rect, labels: &[&str], chosen: usize, id: &str) -> Option<usize> {
    let p = ui.painter().clone();
    segmented_on(ui, &p, rect, labels, chosen, id)
}

/// [`segmented`] painted with `p` (over a popover).
pub fn segmented_on(
    ui: &mut Ui,
    p: &egui::Painter,
    rect: Rect,
    labels: &[&str],
    chosen: usize,
    id: &str,
) -> Option<usize> {
    p.rect_filled(rect, 8, c(theme().segment_track));
    let n = labels.len().max(1) as f32;
    let w = rect.width() / n;
    let mut picked = None;
    for (i, text) in labels.iter().enumerate() {
        let seg = Rect::from_min_size(pos2(rect.left() + i as f32 * w, rect.top()), vec2(w, rect.height()));
        let response = ui.interact(seg, ui.scope_id().with((id, i)), Sense::click());
        let selected = ui.ctx().animate_bool(response.id.with("selected pill"), i == chosen);
        let hover = ui.ctx().animate_bool(response.id.with("hover pill"), response.hovered());
        if selected > 0.0 {
            p.rect_filled(
                seg.shrink(2.0 + (1.0 - selected) * 2.0),
                7,
                c(theme().segment_selected).gamma_multiply(selected),
            );
        }
        if hover > 0.0 && i != chosen {
            p.rect_filled(seg.shrink(2.0), 7, c(theme().highlight).gamma_multiply(hover * 0.22));
        }
        let font = crate::ui::medium(tooncraft_core::chrome::SEGMENT_LABEL);
        p.text(seg.center(), Align2::CENTER_CENTER, *text, font, c(theme().text));
        if response.clicked() && i != chosen {
            picked = Some(i);
        }
    }
    picked
}

/// A slider 4 units tall with a 12-unit thumb, between `lo` and `hi`; `mirrored` fills from the
/// right. Returns a new value while dragged.
fn hslider(ui: &mut Ui, rect: Rect, value: f32, lo: f32, hi: f32, mirrored: bool, id: &str) -> Option<f32> {
    let response = ui.interact(rect, ui.scope_id().with(id), Sense::click_and_drag());
    let (x0, x1) = (rect.left() + 6.0, rect.right() - 6.0);
    let span = (hi - lo).max(1e-6);
    let mut t = ((value - lo) / span).clamp(0.0, 1.0);
    let mut out = None;
    if (response.dragged() || response.clicked())
        && let Some(at) = response.interact_pointer_pos()
    {
        let mut v = ((at.x - x0) / (x1 - x0)).clamp(0.0, 1.0);
        if mirrored {
            v = 1.0 - v;
        }
        t = v;
        out = Some(lo + v * span);
    }
    let p = ui.painter();
    let y = rect.center().y;
    let track = Rect::from_min_max(pos2(rect.left(), y - 2.0), pos2(rect.right(), y + 2.0));
    p.rect_filled(track, 2, c(theme().card_track));
    let tx = if mirrored { x1 - (x1 - x0) * t } else { x0 + (x1 - x0) * t };
    let fill = if mirrored {
        Rect::from_min_max(pos2(tx, track.top()), track.max)
    } else {
        Rect::from_min_max(track.min, pos2(tx, track.bottom()))
    };
    p.rect_filled(fill, 2, c(theme().slider_fill));
    p.circle_filled(pos2(tx, y), 6.0, c(theme().slider_fill));
    out
}

/// A vertical slider 110 tall: the value 0..1 from the bottom. Returns a new value while dragged.
fn vslider(ui: &mut Ui, rect: Rect, value: f32, id: &str) -> Option<f32> {
    let response = ui.interact(rect, ui.scope_id().with(id), Sense::click_and_drag());
    let (y0, y1) = (rect.bottom() - 6.0, rect.top() + 6.0);
    let mut t = value.clamp(0.0, 1.0);
    let mut out = None;
    if (response.dragged() || response.clicked())
        && let Some(at) = response.interact_pointer_pos()
    {
        t = ((y0 - at.y) / (y0 - y1)).clamp(0.0, 1.0);
        out = Some(t);
    }
    let p = ui.painter();
    let x = rect.center().x;
    let track = Rect::from_min_max(pos2(x - 2.0, rect.top()), pos2(x + 2.0, rect.bottom()));
    p.rect_filled(track, 2, c(theme().card_track));
    let ty = y0 - (y0 - y1) * t;
    p.rect_filled(Rect::from_min_max(pos2(track.left(), ty), track.max), 2, c(theme().slider_fill));
    p.circle_filled(pos2(x, ty), 6.0, c(theme().slider_fill));
    out
}

/// Runs `body` on a card of `size` placed 14 above `anchor` (the button's top middle), its arrow
/// pointing down at it; returns the card.
pub(crate) fn card_above(ui: &Ui, id: &str, anchor: Pos2, size: egui::Vec2, body: impl FnOnce(&mut Ui, Rect)) -> Rect {
    let screen = ui.ctx().content_rect();
    let at = anchor - screen.min;
    let place = tooncraft_core::chrome::popover_above(at.x, at.y, size.x, size.y, screen.width(), screen.height());
    card_placed(ui, id, place, body)
}

/// Runs `body` on a card where the core placed it (`place`, in the window's units from its top
/// left), its arrow drawn where the core says; returns the card.
pub(crate) fn card_placed(
    ui: &Ui,
    id: &str,
    place: tooncraft_core::chrome::PopoverPlace,
    body: impl FnOnce(&mut Ui, Rect),
) -> Rect {
    use tooncraft_core::chrome::{ArrowPoints as A, POPOVER_ARROW};
    let screen = ui.ctx().content_rect();
    let card =
        Rect::from_min_size(screen.min + vec2(place.card.x, place.card.y), vec2(place.card.width, place.card.height));
    let tip = screen.min + vec2(place.tip_x, place.tip_y);
    let half = POPOVER_ARROW - 1.0;
    let base = match place.arrow {
        A::Right => Some([pos2(card.right() - 1.0, tip.y - half), pos2(card.right() - 1.0, tip.y + half)]),
        A::Left => Some([pos2(card.left() + 1.0, tip.y - half), pos2(card.left() + 1.0, tip.y + half)]),
        A::Up => Some([pos2(tip.x - half, card.top() + 1.0), pos2(tip.x + half, card.top() + 1.0)]),
        A::Down => Some([pos2(tip.x - half, card.bottom() - 1.0), pos2(tip.x + half, card.bottom() - 1.0)]),
        A::Nowhere => None,
    };
    egui::Area::new(ui.scope_id().with(id)).constrain(false).order(egui::Order::Foreground).fixed_pos(card.min).show(
        ui.ctx(),
        |ui| {
            ui.allocate_rect(card, Sense::click());
            let p = ui.painter().clone();
            popover_card(&p, card);
            if let Some([a, b]) = base {
                p.add(egui::Shape::convex_polygon(vec![a, tip, b], c(theme().background3), Stroke::NONE));
            }
            body(ui, card);
        },
    );
    card
}

/// The onion skin popover, 455 by 473, above the onion button.
pub fn onion(ui: &mut Ui, session: &Session, anchor: Pos2) -> Rect {
    let mut o = session.onion_settings();
    let before = o.clone();
    let card = card_above(ui, "onion popover", anchor, vec2(455.0, 473.0), |ui, r| {
        let at = |x: f32, y: f32| r.min + vec2(x, y);
        let p = ui.painter().clone();
        let mid = r.width() / 2.0;
        p.text(at(14.0, 14.0), Align2::LEFT_TOP, "Onion Skin", crate::ui::semibold(20.0), c(theme().foreground));
        let mode = Rect::from_min_max(at(14.0, 51.0), at(mid - 7.0, 83.0));
        if let Some(i) = segmented(ui, mode, &["Drawings", "Frames"], usize::from(o.by_frames), "onion mode") {
            o.by_frames = i == 1;
        }
        let order = Rect::from_min_max(at(mid + 7.0, 51.0), at(r.width() - 14.0, 83.0));
        if let Some(i) = segmented(ui, order, &["Behind", "In Front"], usize::from(o.in_front), "onion order") {
            o.in_front = i == 1;
        }
        // the counts: the previous one mirrored, the value at the outer end
        let what = if o.by_frames { "Frames" } else { "Drawings" };
        let grey = c(theme().foreground).gamma_multiply(0.7);
        let left = Rect::from_min_max(at(14.0, 99.0), at(mid - 32.0, 146.0));
        let right = Rect::from_min_max(at(mid + 32.0, 99.0), at(r.width() - 14.0, 146.0));
        p.text(
            pos2(left.left(), left.top() + 9.0),
            Align2::LEFT_CENTER,
            o.before.to_string(),
            FontId::proportional(18.0),
            c(theme().foreground),
        );
        p.text(
            pos2(left.right(), left.top() + 9.0),
            Align2::RIGHT_CENTER,
            format!("Previous {what}"),
            FontId::proportional(tooncraft_core::chrome::ONION_LABEL),
            grey,
        );
        p.text(
            pos2(right.right(), right.top() + 9.0),
            Align2::RIGHT_CENTER,
            o.after.to_string(),
            FontId::proportional(18.0),
            c(theme().foreground),
        );
        p.text(
            pos2(right.left(), right.top() + 9.0),
            Align2::LEFT_CENTER,
            format!("Next {what}"),
            FontId::proportional(tooncraft_core::chrome::ONION_LABEL),
            grey,
        );
        let track = |side: Rect| {
            Rect::from_min_max(pos2(side.left(), side.top() + 21.5), pos2(side.right(), side.top() + 41.5))
        };
        if let Some(v) = hslider(ui, track(left), o.before as f32, 0.0, 5.0, true, "onion before") {
            o.before = v.round() as u32;
        }
        if let Some(v) = hslider(ui, track(right), o.after as f32, 0.0, 5.0, false, "onion after") {
            o.after = v.round() as u32;
        }
        let loop_button = Rect::from_center_size(at(mid, 130.5), vec2(50.0, 50.0));
        if o.looped {
            p.rect_filled(loop_button.shrink(3.0), 4, c(theme().highlight));
        }
        icons::draw_on(
            &p,
            loop_button,
            Icon::Loop,
            c(if o.looped { theme().selected_foreground } else { theme().icon }),
            c(if o.looped { theme().highlight } else { theme().background3 }),
        );
        if ui.interact(loop_button, ui.scope_id().with("onion loop"), Sense::click()).clicked() {
            o.looped = !o.looped;
        }
        p.rect_filled(Rect::from_min_max(at(14.0, 157.0), at(r.width() - 14.0, 159.0)), 1, c(theme().popover_border));
        let tint = Rect::from_min_max(at(14.0, 176.0), at(r.width() - 14.0, 208.0));
        if let Some(i) = segmented(ui, tint, &["Tinted", "Original Colors"], usize::from(!o.tinted), "onion tint") {
            o.tinted = i == 0;
        }
        colour_strip(
            &p,
            Rect::from_min_max(at(14.0, 228.0), at(r.width() - 14.0, 249.0)),
            o.before_colour,
            o.after_colour,
        );
        let small = FontId::proportional(tooncraft_core::chrome::ONION_LABEL);
        p.text(at(14.0, 279.0), Align2::LEFT_CENTER, "Opacity", small, grey);
        // the opacities by distance, five a side, with the link between
        for k in 0..5usize {
            let d = 5 - k as i32;
            let x = k as f32 * 42.0;
            let before_rect = Rect::from_min_size(at(x, 300.0), vec2(40.0, 110.0));
            let v = o.before_opacity.get(d as usize - 1).copied().unwrap_or(0.0);
            if let Some(v) = vslider(ui, before_rect, v, &format!("onion before {d}")) {
                session.set_onion_opacity(-d, v);
            }
            let ad = k as i32 + 1;
            let after_rect = Rect::from_min_size(at(247.0 + k as f32 * 42.0, 300.0), vec2(40.0, 110.0));
            let v = o.after_opacity.get(k).copied().unwrap_or(0.0);
            if let Some(v) = vslider(ui, after_rect, v, &format!("onion after {ad}")) {
                session.set_onion_opacity(ad, v);
            }
        }
        let link = Rect::from_center_size(at(mid, 390.0), vec2(40.0, 40.0));
        link_icon(&p, link.center(), o.linked);
        if ui.interact(link, ui.scope_id().with("onion link"), Sense::click()).clicked() {
            o.linked = !o.linked;
        }
        // the out-of-peg buttons: a neighbour given a transform (to move it off its pegs) or put
        // back; the middle one turns out of pegs off, every neighbour back on its pegs
        for k in 0..11i32 {
            let x = if k < 5 {
                k as f32 * 42.0 + 20.0
            } else if k == 5 {
                mid
            } else {
                247.0 + (k - 6) as f32 * 42.0 + 20.0
            };
            let distance = k - 5;
            let lit = match distance {
                0 => o.pegs_on,
                d if d < 0 => o.before_pegs.get((-d - 1) as usize).copied().unwrap_or(false),
                d => o.after_pegs.get((d - 1) as usize).copied().unwrap_or(false),
            };
            let button = Rect::from_center_size(at(x, 444.0), vec2(40.0, 40.0));
            // on its pegs a grey dot; off them the PegsOn icon
            if lit {
                icons::draw_on(&p, button, Icon::PegsOn, c(theme().foreground), c(theme().background3));
            } else {
                p.circle_filled(button.center(), tooncraft_core::chrome::ONION_PEG_DOT / 2.0, c(theme().peg_dot));
            }
            if ui.interact(button, ui.scope_id().with(("onion peg", k)), Sense::click()).clicked() {
                session.toggle_onion_peg(distance);
            }
        }
    });
    // the opacity sliders set the core directly; the rest is set together
    if o != before {
        let fresh = session.onion_settings();
        session.set_onion_settings(OnionSettings {
            before_opacity: fresh.before_opacity,
            after_opacity: fresh.after_opacity,
            ..o
        });
    }
    card
}

/// The strip showing the two sides' colours fading out toward the ends, over a checker.
fn colour_strip(p: &egui::Painter, r: Rect, before: u32, after: u32) {
    let shape = CornerRadius::same(4);
    p.rect_filled(r, shape, c(0x2A2A2A));
    let sq = 6.0;
    let clip = p.with_clip_rect(r);
    let (cols, rows) = ((r.width() / sq).ceil() as i32, (r.height() / sq).ceil() as i32);
    for j in 0..rows {
        for i in (j % 2..cols).step_by(2) {
            let at = pos2(r.left() + i as f32 * sq, r.top() + j as f32 * sq);
            clip.rect_filled(Rect::from_min_size(at, vec2(sq, sq)), 0, Color32::from_white_alpha(51));
        }
    }
    // each half: transparent at the end, the side's colour at the middle
    let steps = 40;
    let half = r.width() / 2.0;
    for s in 0..steps {
        let t = (s as f32 + 0.5) / steps as f32;
        let w = half / steps as f32;
        let left = Rect::from_min_size(pos2(r.left() + s as f32 * w, r.top()), vec2(w + 0.5, r.height()));
        clip.rect_filled(left, 0, c(before).gamma_multiply(t));
        let right = Rect::from_min_size(pos2(r.right() - (s as f32 + 1.0) * w, r.top()), vec2(w + 0.5, r.height()));
        clip.rect_filled(right, 0, c(after).gamma_multiply(t));
    }
}

/// The link between the two opacities: its links hooked together when `closed`.
fn link_icon(p: &egui::Painter, centre: Pos2, closed: bool) {
    let colour = c(theme().foreground).gamma_multiply(0.9);
    let icon = if closed { Icon::Linked } else { Icon::Unlinked };
    icons::draw(p, Rect::from_center_size(centre, vec2(40.0, 40.0)), icon, colour);
}

/// A menu card above `anchor`, its arrow pointing down at it: `groups` of items and labels,
/// separated by lines. Returns the item picked and the card.
pub fn menu_above<T: Copy>(
    ui: &mut Ui,
    id: &str,
    anchor: Pos2,
    width: f32,
    groups: &[Vec<(T, String)>],
) -> (Option<T>, Rect) {
    menu_above_laid(ui, id, anchor, width, groups, 8.0, 53.0)
}

/// [`menu_above`] for a menu of words alone: the core's ends' padding and labels' left for those.
pub fn words_menu_above<T: Copy>(
    ui: &mut Ui,
    id: &str,
    anchor: Pos2,
    width: f32,
    groups: &[Vec<(T, String)>],
) -> (Option<T>, Rect) {
    let s = tooncraft_core::chrome::chrome_sizes();
    menu_above_laid(ui, id, anchor, width, groups, s.action_menu_pad, s.action_label_x)
}

/// A menu attached to a side panel, using the same edge-aware placement as Drawing Layers.
pub fn panel_menu<T: Copy>(
    ui: &mut Ui,
    id: &str,
    kind: tooncraft_core::chrome::PanelMenuKind,
    source: Rect,
    groups: &[Vec<(T, String)>],
    left_handed: bool,
    icon: impl Fn(T) -> Option<Icon>,
) -> (Option<T>, Rect) {
    let screen = ui.ctx().content_rect();
    let height = menu_height(groups, 8.0);
    let at = source.min - screen.min;
    let from = tooncraft_core::alert::Bounds { x: at.x, y: at.y, width: source.width(), height: source.height() };
    let place = tooncraft_core::chrome::panel_menu(kind, from, height, screen.width(), screen.height(), left_handed);
    menu_laid(ui, id, place, groups, 8.0, 53.0, icon)
}

/// A timeline menu of `kind` from `source` (a row's header, a cell), placed by the core (see
/// `tooncraft_core::chrome::timeline_menu`): `groups` of items and labels, separated by lines, each
/// item's `icon` before its label; returns the item clicked and the card.
pub fn timeline_menu<T: Copy>(
    ui: &mut Ui,
    id: &str,
    kind: tooncraft_core::chrome::TimelineMenuKind,
    source: Rect,
    width: f32,
    groups: &[Vec<(T, String)>],
    icon: impl Fn(T) -> Option<Icon>,
) -> (Option<T>, Rect) {
    let screen = ui.ctx().content_rect();
    let height = menu_height(groups, 8.0);
    let at = source.min - screen.min;
    let from = tooncraft_core::alert::Bounds { x: at.x, y: at.y, width: source.width(), height: source.height() };
    let place = tooncraft_core::chrome::timeline_menu(kind, from, width, height, screen.width(), screen.height());
    menu_laid(ui, id, place, groups, 8.0, 53.0, icon)
}

/// A menu's height: `pad` at its ends, 38 a row, 9 between groups.
fn menu_height<T>(groups: &[Vec<T>], pad: f32) -> f32 {
    let rows: usize = groups.iter().map(Vec::len).sum();
    2.0 * pad + rows as f32 * 38.0 + groups.len().saturating_sub(1) as f32 * 9.0
}

/// [`menu_above`] with `pad` at its ends and its labels `label_x` in.
fn menu_above_laid<T: Copy>(
    ui: &mut Ui,
    id: &str,
    anchor: Pos2,
    width: f32,
    groups: &[Vec<(T, String)>],
    pad: f32,
    label_x: f32,
) -> (Option<T>, Rect) {
    let screen = ui.ctx().content_rect();
    let at = anchor - screen.min;
    let height = menu_height(groups, pad);
    let place = tooncraft_core::chrome::popover_above(at.x, at.y, width, height, screen.width(), screen.height());
    menu_laid(ui, id, place, groups, pad, label_x, |_| None)
}

/// A menu's card where the core placed it, `pad` at its ends and its labels `label_x` in, each
/// item's `icon` (if it has one) in its box before the label (as the editor menu's rows). A menu
/// taller than its card (the core fits the card to a short window) scrolls its rows in it, from
/// its top each time it opens.
fn menu_laid<T: Copy>(
    ui: &mut Ui,
    id: &str,
    place: tooncraft_core::chrome::PopoverPlace,
    groups: &[Vec<(T, String)>],
    pad: f32,
    label_x: f32,
    icon: impl Fn(T) -> Option<Icon>,
) -> (Option<T>, Rect) {
    let mut picked = None;
    let whole = menu_height(groups, pad);
    // it opens now when it wasn't shown in the pass before this one
    let shown = ui.scope_id().with((id, "shown in"));
    let pass = ui.ctx().cumulative_pass_nr();
    let opens = ui.ctx().data_mut(|d| {
        let before = d.get_temp::<u64>(shown);
        d.insert_temp(shown, pass);
        before.is_none_or(|b| b + 1 < pass)
    });
    let card = card_placed(ui, id, place, |ui, r| {
        if whole <= r.height() + 0.5 {
            picked = menu_rows(ui, r, id, groups, pad, label_x, &icon);
            return;
        }
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(r));
        let mut rows = egui::ScrollArea::vertical()
            .id_salt((id, "rows"))
            .max_height(r.height())
            .auto_shrink([false; 2])
            .content_margin(egui::Margin::ZERO);
        if opens {
            rows = rows.vertical_scroll_offset(0.0);
        }
        rows.show(&mut inner, |ui| {
            let (all, _) = ui.allocate_exact_size(vec2(r.width(), whole), Sense::hover());
            picked = menu_rows(ui, all, id, groups, pad, label_x, &icon);
        });
    });
    (picked, card)
}

/// A menu's rows down from `r`'s top (see [`menu_laid`]): returns the item clicked.
fn menu_rows<T: Copy>(
    ui: &mut Ui,
    r: Rect,
    id: &str,
    groups: &[Vec<(T, String)>],
    pad: f32,
    label_x: f32,
    icon: &impl Fn(T) -> Option<Icon>,
) -> Option<T> {
    use tooncraft_core::chrome::{EDITOR_MENU_ICON, EDITOR_MENU_ICON_X};
    let mut picked = None;
    let p = ui.painter().clone();
    let mut y = r.top() + pad;
    for (g, group) in groups.iter().enumerate() {
        if g > 0 {
            y += 4.0;
            p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(1.0, c(theme().separator)));
            y += 5.0;
        }
        for (k, (item, text)) in group.iter().enumerate() {
            let row = Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), 38.0));
            if let Some(icon) = icon(*item) {
                let side = vec2(EDITOR_MENU_ICON, EDITOR_MENU_ICON);
                let at = Rect::from_center_size(pos2(row.left() + EDITOR_MENU_ICON_X, row.center().y), side);
                icons::draw_on(&p, at, icon, c(theme().menu_label), c(theme().background3));
            }
            p.text(
                pos2(row.left() + label_x, row.center().y),
                Align2::LEFT_CENTER,
                text,
                FontId::proportional(16.5),
                c(theme().menu_label),
            );
            if ui.interact(row, ui.scope_id().with((id, g, k)), Sense::click()).clicked() {
                picked = Some(*item);
            }
            y += 38.0;
        }
    }
    picked
}

/// A popover card at `card`, with no arrow.
fn card_at(ui: &Ui, id: &str, card: Rect, body: impl FnOnce(&mut Ui, Rect)) -> Rect {
    egui::Area::new(ui.scope_id().with(id)).constrain(false).order(egui::Order::Foreground).fixed_pos(card.min).show(
        ui.ctx(),
        |ui| {
            ui.allocate_rect(card, Sense::click());
            let p = ui.painter().clone();
            popover_card(&p, card);
            body(ui, card);
        },
    );
    card
}

/// The scenes popover, 320 wide, centred on the screen without an arrow: a header with the title
/// and the add button, then a row per scene, the open one highlighted. Returns whether a scene was
/// picked or added (which closes it), and the card.
pub fn scenes(ui: &mut Ui, session: &Session, state: &mut crate::ui::UiState) -> (bool, Rect) {
    use tooncraft_core::LayerList;
    let scenes = session.scenes();
    let row_h = tooncraft_core::list_looks().scene_row;
    let mut done = false;
    let screen = ui.ctx().content_rect();
    let b = tooncraft_core::scenes_card(screen.width(), screen.height(), scenes.names.len() as u32);
    let at = Rect::from_min_size(screen.min + vec2(b.x, b.y), vec2(b.width, b.height));
    let card = card_at(ui, "scenes popover", at, |ui, r| {
        let p = ui.painter().clone();
        p.text(r.min + vec2(20.0, 20.0), Align2::LEFT_TOP, "Scenes", crate::ui::semibold(20.0), c(theme().foreground));
        let add = Rect::from_min_size(pos2(r.right() - 56.0, r.top() + 6.0), vec2(50.0, 50.0));
        icons::draw_on(&p, add, Icon::Add, c(theme().foreground).gamma_multiply(0.8), c(theme().background3));
        if ui.interact(add, ui.scope_id().with("add scene"), Sense::click()).clicked() {
            session.add_scene();
            done = true;
        }
        // the scenes: held and dragged to a new place, swiped left for Rename, Duplicate, Delete
        let list =
            Rect::from_min_size(pos2(r.left(), r.top() + 62.0), vec2(r.width(), row_h * scenes.names.len() as f32));
        let area = crate::reorder::ListArea {
            list: LayerList::Scenes,
            origin: list.min,
            width: list.width(),
            visible: list.height(),
            scrolled: 0.0,
        };
        let view = area.view(ui, session);
        let swipe = crate::reorder::swipe_views(ui, session);
        let row_at = |i: usize| {
            let top = area.top(view.as_ref(), i, i as f32 * row_h);
            Rect::from_min_size(pos2(list.left(), top), vec2(list.width(), row_h))
        };
        let rows: Vec<Option<Rect>> = (0..scenes.names.len()).map(|i| Some(row_at(i))).collect();
        let blocked: Vec<Rect> =
            state.renaming_scene.as_ref().and_then(|(k, _)| rows.get(*k).copied().flatten()).into_iter().collect();
        if let Some(i) = area.input(ui, session, state, &rows, &blocked) {
            session.select_scene(i as u32);
            done = true;
        }
        if let Some(tooncraft_core::editor::SwipeOutcome::RenameScene { index }) = session.take_swipe_outcome() {
            let name = scenes.names.get(index as usize).cloned().unwrap_or_default();
            state.renaming_scene = Some((index as usize, name));
        }
        let clipped = p.with_clip_rect(list);
        for (i, name) in scenes.names.iter().enumerate() {
            let row = row_at(i);
            let open = i as u32 == scenes.open;
            let draw = |p: &egui::Painter, row: Rect| {
                p.rect_filled(row, 0, c(if open { theme().accent2 } else { theme().background2 }));
                p.text(
                    pos2(row.left() + 20.0, row.center().y),
                    Align2::LEFT_CENTER,
                    name,
                    FontId::proportional(15.0),
                    c(if open { theme().selected_foreground } else { theme().icon }),
                );
            };
            match view.as_ref().filter(|v| v.index as usize == i) {
                // its place stays empty while its picture is dragged
                Some(v) if !v.in_place => {}
                Some(v) if v.scale != 1.0 => draw(&area.lifted(ui, row, v.scale), row),
                _ => {
                    let (shift, actions) = crate::reorder::shift_of(view.as_ref(), &swipe, LayerList::Scenes, i);
                    crate::reorder::action_strip(&clipped, row, shift, &actions);
                    draw(&clipped, row.translate(vec2(shift.min(0.0), 0.0)));
                }
            }
            // Rename: the name edited in place
            if state.renaming_scene.as_ref().is_some_and(|(k, _)| *k == i) {
                let field =
                    Rect::from_min_size(pos2(row.left() + 14.0, row.center().y - 12.0), vec2(row.width() - 28.0, 24.0));
                let mut typed = Typed::Going;
                if let Some((_, text)) = state.renaming_scene.as_mut() {
                    let edit = ui.put(field, egui::TextEdit::singleline(text).font(FontId::proportional(15.0)));
                    typed = crate::ui::typing(ui, &edit, text);
                }
                if typed != Typed::Going
                    && let Some((index, text)) = state.renaming_scene.take()
                    && typed == Typed::Kept
                {
                    session.rename_scene(index as u32, text);
                }
            }
        }
        if let Some(v) = &view
            && let Some((rect, painter)) = area.preview(ui, v)
            && let Some(name) = scenes.names.get(v.index as usize)
        {
            painter.rect_filled(rect, 0, c(theme().background3));
            painter.text(
                pos2(rect.left() + 20.0, rect.center().y),
                Align2::LEFT_CENTER,
                name,
                FontId::proportional(15.0),
                c(theme().icon),
            );
        }
    });
    (done, card)
}

/// The loop popover, 300 by 160, above the loop button: its Start and End fields typed into (a
/// click starts typing, leaving the field keeps it), Normal or Boomerang.
pub fn looping(ui: &mut Ui, session: &Session, state: &mut crate::ui::UiState, anchor: Pos2) -> Rect {
    let mut l = session.loop_settings();
    let before = l.clone();
    let card = card_above(ui, "loop popover", anchor, vec2(300.0, 160.0), |ui, r| {
        let at = |x: f32, y: f32| r.min + vec2(x, y);
        let p = ui.painter().clone();
        let mid = r.width() / 2.0;
        p.text(at(16.0, 16.0), Align2::LEFT_TOP, "Loop", crate::ui::semibold(20.0), c(theme().foreground));
        for (k, name) in ["Start", "End"].into_iter().enumerate() {
            let start = k == 0;
            let field = if k == 0 {
                Rect::from_min_max(at(12.0, 60.0), at(mid - 6.0, 92.0))
            } else {
                Rect::from_min_max(at(mid + 6.0, 60.0), at(r.width() - 12.0, 92.0))
            };
            p.rect_filled(field, 7, c(theme().row));
            p.rect_stroke(field, 7, Stroke::new(1.0, c(theme().field_border)), egui::StrokeKind::Inside);
            let grey = c(theme().foreground).gamma_multiply(0.7);
            p.text(field.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, name, FontId::proportional(14.0), grey);
            let typing = state.loop_field.as_ref().is_some_and(|(i, _)| *i == k);
            if typing {
                let text_rect = Rect::from_min_max(field.min + vec2(50.0, 4.0), field.max - vec2(10.0, 4.0));
                let mut typed = Typed::Going;
                if let Some((_, text)) = state.loop_field.as_mut() {
                    let edit = ui.put(
                        text_rect,
                        egui::TextEdit::singleline(text)
                            .font(FontId::proportional(16.0))
                            .align(Align2::RIGHT_CENTER)
                            .frame(egui::Frame::NONE),
                    );
                    typed = crate::ui::typing(ui, &edit, text);
                }
                if typed != Typed::Going
                    && let Some((_, text)) = state.loop_field.take()
                    && typed == Typed::Kept
                {
                    session.type_loop_field(start, text);
                    l = session.loop_settings();
                }
            } else {
                // unset, the start shows 0 and the end the clip's length
                p.text(
                    field.right_center() - vec2(10.0, 0.0),
                    Align2::RIGHT_CENTER,
                    session.loop_field(start),
                    FontId::proportional(16.0),
                    c(theme().foreground),
                );
                let response = ui.interact(field, ui.scope_id().with(("loop field", k)), Sense::click());
                if response.clicked() {
                    state.loop_field = Some((k, session.loop_field(start)));
                }
            }
        }
        let mode = Rect::from_min_max(at(12.0, r.height() - 18.0 - 32.0), at(r.width() - 12.0, r.height() - 18.0));
        if let Some(i) = segmented(ui, mode, &["Normal", "Boomerang"], usize::from(l.boomerang), "loop mode") {
            l.boomerang = i == 1;
        }
    });
    if l != before {
        session.set_loop_settings(LoopSettings { ..l });
    }
    card
}
