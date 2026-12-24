//! The Settings sheet: the tabs on the left, the chosen tab's cards on the right, a choice row's
//! pushed list, and the pressure curve page. What each row shows and does is the core's; the
//! places inside a row are measured.

use crate::ui::theme;
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use tooncraft_core::label_fit::{ROW_NAME, SEGMENTS_NAME, SLIDER_NAME};
use tooncraft_core::{
    Session, SettingsButton, SettingsCard, SettingsControl, SettingsItem, SettingsKind, SettingsOutcome, SettingsTab,
    settings_tabs,
};

use crate::icons::{self, Icon};
use crate::label_fit;
use crate::scroll::ScrollList;
use crate::ui::{bold, c, semibold};
use tooncraft_core::chrome::cards::{SliderDrag, slider_drag};
use tooncraft_core::chrome::scroll_within;

/// The sheet's top (below the screen's top), its corners, the tabs' column and the cards' place.
const SHEET_RADIUS: u8 = 10;
const TABS_TOP: f32 = 65.0;
const TAB_ROW: f32 = 50.0;
const CONTENT_X: f32 = 214.0;
const CARD_X: f32 = 221.0;
const CARD_RIGHT_GAP: f32 = 7.25;
const CARD_TOP: f32 = 11.0;
const INSET: f32 = 11.25;
const PICKER_ROW: f32 = 43.0;
/// The pressure curve page: the way back, the title, the square (its margins and top) and the
/// Reset button under it.
const CURVE_BACK_Y: f32 = 26.0;
const CURVE_TITLE_X: f32 = 60.5;
const CURVE_TITLE_Y: f32 = 74.75;
const CURVE_MARGIN: f32 = 58.75;
const CURVE_TOP: f32 = 114.0;
const CURVE_RESET_GAP: f32 = 22.0;
const CURVE_RESET_OUT: f32 = 5.5;
const CURVE_REACH: f32 = 14.0;
/// A slider thumb's radius at rest.
const THUMB: f32 = 6.0;
/// How far the sheet is pulled down (by its title, or by its tabs or cards from their top) before
/// it closes when let go, and the room left under the last tab.
const PULL_TO_CLOSE: f32 = 80.0;
const TABS_BOTTOM: f32 = 10.0;

/// The sheet's parts that scroll: the tabs' column and the right side (the cards, or a pushed list).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Tabs,
    Cards,
}

/// A press in a part that scrolls, kept between frames: where it went down and was last, and the way
/// it goes (the core's `slider_drag`: up or down scrolls the part, or pulls the sheet down from its
/// top; across is a slider's).
#[derive(Clone, Copy, Debug, PartialEq)]
struct SheetPress {
    part: Part,
    start: Pos2,
    last: Pos2,
    way: SliderDrag,
}

/// The sheet's own state between frames.
#[derive(Default)]
pub struct SettingsUi {
    /// The tab shown (None until the sheet opens), and where to scroll to when it does.
    tab: Option<SettingsTab>,
    to_fill: bool,
    /// Info's sizes were measured since the sheet or the tab opened (once each).
    measured: bool,
    /// The list a choice row pushed, or the pressure curve page.
    picker: Option<SettingsControl>,
    curve: bool,
    scroll: f32,
    /// How far the tabs' column and a pushed list are scrolled.
    tabs_scroll: f32,
    list_scroll: f32,
    pull: f32,
    /// A press in the tabs or the right side, which may scroll them or pull the sheet.
    press: Option<SheetPress>,
    dragging: Option<SettingsControl>,
    /// A field being typed into, with its text.
    editing: Option<(SettingsControl, String)>,
    /// The curve's point held (and whether it moved, and whether it was there before the press),
    /// and a point's menu.
    curve_drag: Option<(u32, bool, bool)>,
    curve_menu: Option<(u32, Pos2)>,
    alert: Option<(String, String)>,
    /// An alert without buttons (a backup's end, a cleanup's), its title and message, when it came
    /// (the interface's clock) and how long it stays.
    notice: Option<(String, String, f64, f32)>,
    /// A progress sheet (title, message), whether it has been drawn (the work runs once it shows),
    /// and the button whose work it is (none: Clean Up Project Storage's).
    working: Option<(String, String, bool)>,
    work: Option<SettingsButton>,
    /// An alert asking before a button's work: title, message, the button going ahead and whether
    /// it is red, and the button whose work it is.
    confirm: Option<(String, String, String, bool, SettingsButton)>,
    /// A button closed the sheet (Crop).
    close: bool,
    /// The Plugins tab's own state.
    pub plugins: crate::plugins_ui::PluginsPage,
    /// The pass the sheet was last drawn in, and whether a press began beside the card while it
    /// showed (only such a press's click closes it: the click that opened it, on a button beside
    /// it, began before it showed).
    drawn_pass: Option<u64>,
    pressed_beside: bool,
}

impl SettingsUi {
    /// Opens on `tab` (the fill tool's More: Tools, at the Fill card).
    pub fn open(&mut self, tab: SettingsTab, to_fill: bool) {
        *self = SettingsUi { tab: Some(tab), to_fill, ..SettingsUi::default() };
    }

    /// For snapshots: the tab scrolled to its end, the pressure curve page, a choice row's list.
    pub fn scroll_to_end(&mut self) {
        self.scroll = f32::MAX;
    }

    pub fn show_curve(&mut self) {
        self.curve = true;
    }

    pub fn show_choices(&mut self, control: SettingsControl) {
        self.picker = Some(control);
    }

    /// Shows what the session said outside the sheet's own taps (keys refused while recording),
    /// as a tap on a button shows what it did.
    pub(crate) fn outcome(&mut self, ui: &Ui, outcome: SettingsOutcome) {
        show(ui, self, outcome);
    }

    /// The alert asking first, the progress sheet and the notice showing now (for tests).
    #[cfg(test)]
    pub(crate) fn showing(&self) -> (bool, bool, Option<String>) {
        (self.confirm.is_some(), self.working.is_some(), self.notice.as_ref().map(|n| n.0.clone()))
    }

    /// How far the chosen tab's cards, the tabs' column and a pushed list are scrolled (for tests).
    #[cfg(test)]
    pub(crate) fn scrolled(&self) -> (f32, f32, f32) {
        (self.scroll, self.tabs_scroll, self.list_scroll)
    }

    /// The title of the alert shown, if any.
    #[cfg(test)]
    pub(crate) fn alert_title(&self) -> Option<&str> {
        self.alert.as_ref().map(|a| a.0.as_str())
    }
}

fn text(p: &egui::Painter, at: Pos2, align: Align2, s: &str, font: FontId, colour: u32) {
    p.text(at, align, s, font, c(colour));
}

fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

/// A row's label: medium, sized so Inter's widths match the reference's.
fn label_font() -> FontId {
    crate::ui::medium(14.0)
}

/// Where a slider's thumb sits for `pos` (0..1): its edge meets the track's ends.
fn thumb_x(x0: f32, x1: f32, pos: f32) -> f32 {
    x0 + THUMB + (x1 - x0 - 2.0 * THUMB).max(0.0) * pos
}

/// A hit area over the sheet, `id` unique.
fn hit(ui: &Ui, id: egui::Id, rect: Rect, sense: Sense) -> egui::Response {
    egui::Area::new(id)
        .constrain(false)
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .show(ui.ctx(), |ui| ui.allocate_rect(rect, sense))
        .inner
}

/// Draws the sheet over `screen`; None once it is closed (pulled down by its header, or Escape).
pub fn sheet(ui: &mut Ui, session: &Session, st: &mut SettingsUi, screen: Rect) -> Option<Rect> {
    let tab = *st.tab.get_or_insert_with(|| session.settings_tab());
    if st.close {
        *st = SettingsUi::default();
        return None;
    }
    if let Some((title, message, drawn)) = st.working.clone() {
        draw_sheet(ui, session, st, screen, tab);
        crate::export::progress_sheet(ui, screen, &title, None, false);
        if drawn {
            // the sheet is on the screen: the work runs (the page is built again after)
            let outcome = match st.work.take() {
                Some(button) => session.settings_work(button),
                None => session.clean_up_storage(),
            };
            st.working = None;
            show(ui, st, outcome);
        } else {
            st.working = Some((title, message, true));
            ui.ctx().request_repaint();
        }
        return Some(screen);
    }
    if let Some((title, message, since, seconds)) = st.notice.clone() {
        draw_sheet(ui, session, st, screen, tab);
        let now = ui.input(|i| i.time);
        if !crate::backup::notice(ui, screen, (&title, &message), since, seconds, now) {
            st.notice = None;
        }
        return Some(screen);
    }
    if let Some((title, message, confirm, destructive, button)) = st.confirm.clone() {
        draw_sheet(ui, session, st, screen, tab);
        let buttons = [("Cancel", false), (confirm.as_str(), destructive)];
        if let Some(i) = crate::projects::top_alert(ui, screen, &title, &message, &buttons) {
            st.confirm = None;
            if i == 1 {
                let outcome = session.settings_confirmed(button);
                show(ui, st, outcome);
            }
        }
        return Some(screen);
    }
    if let Some((title, message)) = st.alert.clone() {
        draw_sheet(ui, session, st, screen, tab);
        if crate::projects::top_alert(ui, screen, &title, &message, &[("OK", false)]).is_some() {
            st.alert = None;
        }
        return Some(screen);
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) && st.editing.is_none() {
        if session.settings_recording().is_some() {
            session.settings_stop_recording();
        } else if st.curve_menu.is_some() {
            st.curve_menu = None;
        } else if st.picker.is_some() || st.curve {
            st.picker = None;
            st.list_scroll = 0.0;
            st.curve = false;
        } else {
            session.settings_stop_recording();
            *st = SettingsUi::default();
            return None;
        }
    }
    if !draw_sheet(ui, session, st, screen, tab) {
        session.settings_stop_recording();
        *st = SettingsUi::default();
        return None;
    }
    Some(screen)
}

/// Shows what a button did: an alert (or one asking first), a notice, a progress sheet, or the
/// sheet closed.
fn show(ui: &Ui, st: &mut SettingsUi, outcome: SettingsOutcome) {
    match outcome {
        SettingsOutcome::Alert { title, message } => st.alert = Some((title, message)),
        SettingsOutcome::Notice { title, message, seconds } => {
            st.notice = Some((title, message, ui.input(|i| i.time), seconds));
        }
        SettingsOutcome::CleanUp { title, message } => {
            st.working = Some((title, message, false));
            st.work = None;
            ui.ctx().request_repaint();
        }
        SettingsOutcome::Working { title, button } => {
            st.working = Some((title, String::new(), false));
            st.work = Some(button);
            ui.ctx().request_repaint();
        }
        SettingsOutcome::Confirm { title, message, confirm, destructive, button } => {
            st.confirm = Some((title, message, confirm, destructive, button));
        }
        SettingsOutcome::Close => st.close = true,
        SettingsOutcome::Nothing => {}
    }
}

/// The sheet's frame; false when it was pulled closed.
fn draw_sheet(ui: &mut Ui, session: &Session, st: &mut SettingsUi, screen: Rect, tab: SettingsTab) -> bool {
    let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("settings sheet"));
    let p = ui.ctx().layer_painter(layer);
    p.rect_filled(screen, 0, crate::ui::shade(theme().dim));
    // a sheet from under the top, or on a wide screen a card in the middle (a tap beside it closes it)
    let place = tooncraft_core::settings_sheet_place(screen.width(), screen.height());
    let frame = Rect::from_min_size(screen.min + vec2(place.x, place.y), vec2(place.width, place.height));
    let top = frame.top() + if place.card { 0.0 } else { st.pull.max(0.0) };
    let sheet = Rect::from_min_max(pos2(frame.left(), top), pos2(frame.right(), frame.bottom().max(top)));
    let r = place.radius.round() as u8;
    let corners = if place.card { CornerRadius::same(r) } else { CornerRadius { nw: r, ne: r, sw: 0, se: 0 } };
    p.rect_filled(sheet, corners, c(theme().background3));
    // everything under the sheet is out of reach
    crate::ui::sink(ui, ui.scope_id().with("settings sink"), screen);
    let free = st.alert.is_none() && st.confirm.is_none() && st.notice.is_none() && st.working.is_none();
    // (shown since the last pass: a press now began while it showed)
    let pass = ui.ctx().cumulative_pass_nr();
    let showing = st.drawn_pass.is_some_and(|p| p.saturating_add(1) == pass);
    st.drawn_pass = Some(pass);
    if !showing {
        st.pressed_beside = false;
    }
    if place.card {
        // a tap beside the card closes it: one pressed beside it while it shows
        let (pressed, clicked, at) =
            ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_clicked(), i.pointer.interact_pos()));
        let beside = at.is_some_and(|at| !sheet.contains(at));
        if pressed && showing {
            st.pressed_beside = beside;
        }
        if free && clicked && beside && st.pressed_beside {
            st.pressed_beside = false;
            return false;
        }
    } else {
        // pulled down by the header far enough, it closes
        let head = Rect::from_min_size(pos2(frame.left(), top), vec2(CONTENT_X, 60.0));
        let pull = hit(ui, ui.scope_id().with("settings pull"), head, Sense::drag());
        if pull.dragged() {
            st.pull += pull.drag_delta().y;
        } else if pull.drag_stopped() {
            if st.pull > PULL_TO_CLOSE {
                return false;
            }
            st.pull = 0.0;
        }
    }
    let x = frame.left();
    text(&p, pos2(x + 20.0, top + 32.5), Align2::LEFT_CENTER, "Settings", bold(34.0), theme().foreground);
    let card_x0 = x + CARD_X;
    let card_x1 = frame.right() - CARD_RIGHT_GAP;
    let content = Rect::from_min_max(pos2(card_x0, top + CARD_TOP), pos2(card_x1, sheet.bottom()));
    let tabs_view = Rect::from_min_max(pos2(x, top + TABS_TOP), pos2(x + CONTENT_X, sheet.bottom()));
    // a press in the tabs or the cards (nothing over the sheet): it may scroll them or pull the sheet
    if !watch_press(ui, st, free && !st.curve, [(Part::Tabs, tabs_view), (Part::Cards, content)]) {
        return false;
    }
    let tabs = settings_tabs();
    let tabs_height = tabs.len() as f32 * TAB_ROW + TABS_BOTTOM;
    st.tabs_scroll =
        scroll_part(ui, st, (ScrollList::SettingsTabs, Part::Tabs), tabs_view, st.tabs_scroll, tabs_height, free);
    let pt = p.with_clip_rect(tabs_view);
    for (i, t) in tabs.iter().enumerate() {
        let y = tabs_view.top() + i as f32 * TAB_ROW - st.tabs_scroll;
        let on = t.tab == tab;
        let row = Rect::from_min_max(pos2(x + 19.0, y), pos2(x + 195.0, y + TAB_ROW));
        if row.bottom() <= tabs_view.top() || row.top() >= tabs_view.bottom() {
            continue;
        }
        let under = if on { theme().chosen } else { theme().background3 };
        if on {
            pt.rect_filled(row, 8, c(theme().chosen));
        }
        let colour = if on { theme().selected_foreground } else { theme().tab_text };
        let icon = Rect::from_center_size(pos2(x + 44.0, y + TAB_ROW / 2.0), vec2(40.0, 40.0));
        icons::draw_on(&pt, icon, t.icon, c(colour), c(under));
        text(&pt, pos2(x + 74.5, y + TAB_ROW / 2.0), Align2::LEFT_CENTER, &t.label, semibold(19.0), colour);
        let tapped = hit(ui, ui.scope_id().with(("settings tab", i)), row.intersect(tabs_view), Sense::click());
        if tapped.clicked() && !on {
            session.set_settings_tab(t.tab);
            // the tabs' column stays where it was scrolled
            let tabs_scroll = st.tabs_scroll;
            st.open(t.tab, false);
            st.tabs_scroll = tabs_scroll;
        }
    }
    if st.curve {
        curve_page(ui, session, st, &p, Rect::from_min_max(pos2(x + CONTENT_X, top), sheet.max));
        return true;
    }
    if tab == SettingsTab::Plugins {
        // the plugins' own cards
        crate::plugins_ui::page(ui, session, &mut st.plugins, layer, content, screen);
        return true;
    }
    let pc = p.with_clip_rect(content);
    if let Some(control) = st.picker {
        picker(ui, session, st, &pc, content, control, free);
        return true;
    }
    // Info's sizes measured on the disk once as the tab shows (the page itself never reads it)
    if tab == SettingsTab::Info && !std::mem::replace(&mut st.measured, true) {
        session.settings_measure();
    }
    let page = session.settings_page(tab);
    let height = page.height + 20.0;
    if std::mem::take(&mut st.to_fill) {
        st.scroll = scroll_within(page.fill_top.unwrap_or(0.0), height, content.height());
    }
    st.scroll = scroll_part(ui, st, (ScrollList::SettingsCards, Part::Cards), content, st.scroll, height, free);
    let mut y = content.top() - st.scroll;
    for (k, card) in page.cards.iter().enumerate() {
        let r = Rect::from_min_max(pos2(card_x0, y), pos2(card_x1, y + card.height));
        if r.bottom() > content.top() && r.top() < content.bottom() {
            draw_card(ui, session, st, &pc, card, r, content, k);
        }
        y += card.height + tooncraft_core::settings_sizes().card_gap;
    }
    true
}

/// Follows the pointer's press over the sheet's scrolling `parts` (`free`: nothing lies over the
/// sheet): a press begun in one is kept, the way it goes told once it has gone far enough (the
/// core's `slider_drag`); let go with the sheet pulled down past [`PULL_TO_CLOSE`], false (it
/// closes).
fn watch_press(ui: &Ui, st: &mut SettingsUi, free: bool, parts: [(Part, Rect); 2]) -> bool {
    let (pressed, down, at) =
        ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.interact_pos()));
    if pressed {
        let part = at.filter(|_| free).and_then(|p| parts.iter().find(|(_, r)| r.contains(p)).map(|(k, _)| (*k, p)));
        st.press = part.map(|(part, p)| SheetPress { part, start: p, last: p, way: SliderDrag::Undecided });
    }
    if let (Some(press), Some(q)) = (st.press.as_mut(), at)
        && press.way == SliderDrag::Undecided
    {
        press.way = slider_drag(q.x - press.start.x, q.y - press.start.y, true);
    }
    if !down && st.press.take().is_some() {
        if st.pull > PULL_TO_CLOSE {
            return false;
        }
        st.pull = 0.0;
    }
    true
}

/// Scrolls `list` in `part` (`scroll` of its `content` tall, shown in `view`); a press begun in it
/// going down at its top pulls the sheet down instead (as a sheet's list does). Returns the scroll,
/// kept within the content.
fn scroll_part(
    ui: &Ui,
    st: &mut SettingsUi,
    (list, part): (ScrollList, Part),
    view: Rect,
    scroll: f32,
    content: f32,
    free: bool,
) -> f32 {
    let (hover, at) = ui.input(|i| (i.pointer.hover_pos(), i.pointer.interact_pos()));
    let mut pulls = false;
    if let (Some(press), Some(q)) = (st.press.as_mut(), at)
        && press.part == part
    {
        let dy = q.y - press.last.y;
        press.last = q;
        pulls = press.way == SliderDrag::Scroll && (st.pull > 0.0 || (scroll <= 0.0 && dy > 0.0));
        if pulls {
            st.pull = (st.pull + dy).max(0.0);
        }
    }
    let over = free && hover.is_some_and(|at| view.contains(at));
    crate::scroll::list(list, view, content - view.height(), over).held(pulls.then_some(false)).show(ui, scroll)
}

fn draw_card(
    ui: &mut Ui,
    session: &Session,
    st: &mut SettingsUi,
    p: &egui::Painter,
    card: &SettingsCard,
    r: Rect,
    clip: Rect,
    k: usize,
) {
    p.rect_filled(r, 10, c(theme().settings_card));
    let (x0, x1) = (r.left() + INSET, r.right() - INSET);
    let mut y = r.top();
    for (g, group) in card.groups.iter().enumerate() {
        if group.line {
            let ly = y + tooncraft_core::settings_sizes().line_y;
            p.rect_filled(Rect::from_min_max(pos2(x0, ly), pos2(x1, ly + 2.0)), 0, c(theme().settings_separator));
        }
        if let Some(title) = &group.title {
            text(p, pos2(x0, y + group.title_y), Align2::LEFT_CENTER, title, semibold(16.0), theme().settings_label);
        }
        y += group.top;
        for (n, row) in group.rows.iter().enumerate() {
            let rr = Rect::from_min_max(pos2(r.left(), y), pos2(r.right(), y + row.height));
            if rr.bottom() > clip.top() && rr.top() < clip.bottom() {
                draw_row(ui, session, st, p, row, rr, (x0, x1), clip, (k, g, n));
            }
            y += row.height;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_row(
    ui: &mut Ui,
    session: &Session,
    st: &mut SettingsUi,
    p: &egui::Painter,
    row: &SettingsItem,
    r: Rect,
    (x0, x1): (f32, f32),
    clip: Rect,
    key: (usize, usize, usize),
) {
    let id = ui.scope_id().with(("settings row", key));
    let area = |ui: &Ui, rect: Rect, sense: Sense, n: usize| hit(ui, id.with(n), rect.intersect(clip), sense);
    // the name in the row's middle with `room` for it, a value ending at `x`, and the room the two
    // have in `inner`
    let name = |y: f32, room: f32, height: f32| {
        label_fit::name(p, pos2(x0, y), &row.label, &label_font(), c(theme().settings_label), room, height);
    };
    let value_text = |x: f32, y: f32, value: &str, size: f32, colour: u32, room: f32| {
        label_fit::value(p, pos2(x, y), value, &regular(size), c(colour), room, ROW_NAME);
    };
    let share = |value: &str, size: f32, inner: f32| {
        label_fit::share(p, inner, (&row.label, &label_font()), (value, &regular(size)))
    };
    let inner = x1 - x0;
    let mid = r.center().y;
    match &row.kind {
        SettingsKind::Slider { position, text: value } => {
            let room = share(value, 14.0, inner);
            // (two lines of it stay over the track)
            name(r.top() + 23.0, room.label, SLIDER_NAME);
            value_text(x1, r.top() + 21.25, value, 14.0, theme().settings_label, room.value);
            let ty = r.top() + 43.5;
            let response = area(ui, r, Sense::click_and_drag(), 0);
            let mut pos = position.clamp(0.0, 1.0);
            // a press going up or down scrolls the cards (or pulls the sheet): the slider stays
            let across = st.press.is_none_or(|p| p.way == SliderDrag::Slider);
            if ((response.dragged() && across) || response.clicked())
                && let Some(at) = response.interact_pointer_pos()
            {
                pos = ((at.x - x0 - THUMB) / (x1 - x0 - 2.0 * THUMB).max(1.0)).clamp(0.0, 1.0);
                session.settings_slider(row.control, pos);
            }
            st.dragging =
                if response.dragged() { Some(row.control) } else { st.dragging.filter(|c| *c != row.control) };
            let track = Rect::from_min_max(pos2(x0, ty - 2.0), pos2(x1, ty + 2.0));
            let tx = thumb_x(x0, x1, pos);
            p.rect_filled(track, 2, c(theme().settings_track));
            p.rect_filled(Rect::from_min_max(track.min, pos2(tx, track.bottom())), 2, c(theme().slider_fill));
            let radius = if st.dragging == Some(row.control) { 15.0 } else { 6.0 };
            p.circle_filled(pos2(tx, ty), radius, c(theme().thumb));
        }
        SettingsKind::Toggle { on } => {
            name(mid, inner - 51.0, ROW_NAME);
            let sw = Rect::from_min_size(pos2(x1 - 51.0, mid - 15.5), vec2(51.0, 31.0));
            p.rect_filled(sw, 15.5, c(if *on { theme().accent1 } else { theme().toggle_off }));
            let kx = if *on { sw.right() - 15.5 } else { sw.left() + 15.5 };
            p.circle_filled(pos2(kx, sw.center().y), 13.5, Color32::WHITE);
            if area(ui, r, Sense::click(), 0).clicked() {
                session.settings_toggle(row.control, !on);
            }
        }
        SettingsKind::Choice { value } => {
            let room = share(value, 16.1, inner - 22.5);
            name(mid, room.label, ROW_NAME);
            value_text(x1 - 22.5, mid, value, 16.1, theme().foreground, room.value);
            let chevron = Rect::from_center_size(pos2(x1 - 6.75, mid), vec2(25.0, 25.0));
            icons::draw_on(p, chevron, Icon::Chevron, c(theme().foreground), c(theme().settings_card));
            if area(ui, r, Sense::click(), 0).clicked() {
                st.picker = Some(row.control);
            }
        }
        SettingsKind::Disclosure => {
            name(mid, inner - 19.25, ROW_NAME);
            let chevron = Rect::from_center_size(pos2(x1 - 6.75, mid), vec2(25.0, 25.0));
            icons::draw_on(p, chevron, Icon::Chevron, c(theme().foreground), c(theme().settings_card));
            if area(ui, r, Sense::click(), 0).clicked() && row.control == SettingsControl::PressureCurve {
                st.curve = true;
            }
        }
        SettingsKind::Segments { labels, chosen } => {
            name(r.top() + 19.75, inner, SEGMENTS_NAME);
            let seg = Rect::from_min_max(pos2(x0, r.top() + 36.25), pos2(x1, r.top() + 68.25));
            p.rect_filled(seg, 8, c(theme().segment_track));
            let w = seg.width() / labels.len().max(1) as f32;
            for (i, l) in labels.iter().enumerate() {
                let part = Rect::from_min_size(pos2(seg.left() + i as f32 * w, seg.top()), vec2(w, seg.height()));
                if i == *chosen as usize {
                    p.rect_filled(part.shrink(2.0), 6, c(theme().segment_selected));
                }
                label_fit::segment(p, part, l, &regular(13.3), c(theme().text));
                if area(ui, part, Sense::click(), i + 1).clicked() {
                    session.settings_segment(row.control, i as u32);
                }
            }
        }
        SettingsKind::Value { text: value } => {
            let room = share(value, 14.0, inner);
            name(mid, room.label, ROW_NAME);
            value_text(x1, mid, value, 14.0, theme().value, room.value);
        }
        SettingsKind::Field { text: value, .. } => {
            let editing = st.editing.as_ref().is_some_and(|(control, _)| *control == row.control);
            let room = share(value, 14.0, inner);
            name(mid, if editing { room.label.min(inner * 0.5) } else { room.label }, ROW_NAME);
            if editing {
                let field = Rect::from_min_max(pos2(x0 + (x1 - x0) * 0.5, mid - 10.0), pos2(x1, mid + 10.0));
                let mut done = None;
                egui::Area::new(id.with("field"))
                    .constrain(false)
                    .order(egui::Order::Tooltip)
                    .fixed_pos(field.min)
                    .show(ui.ctx(), |ui| {
                        if let Some((_, typed)) = st.editing.as_mut() {
                            let edit = ui.add_sized(
                                field.size(),
                                egui::TextEdit::singleline(typed)
                                    .font(regular(14.0))
                                    .align(Align2::RIGHT_CENTER)
                                    .frame(egui::Frame::NONE)
                                    .margin(egui::Margin::ZERO)
                                    .text_color(c(theme().text)),
                            );
                            match crate::ui::typing(ui, &edit, typed) {
                                crate::ui::Typed::Going => {}
                                crate::ui::Typed::Kept => done = Some(Some(typed.clone())),
                                crate::ui::Typed::Escaped => done = Some(None),
                            }
                        }
                    });
                if let Some(typed) = done {
                    if let Some(typed) = typed {
                        session.settings_text(row.control, typed);
                    }
                    st.editing = None;
                }
            } else {
                value_text(x1, mid, value, 14.0, theme().text, room.value);
                if area(ui, r, Sense::click(), 0).clicked() {
                    st.editing = Some((row.control, value.clone()));
                }
            }
        }
        SettingsKind::Colour { rgb } => {
            name(mid, inner - 29.5, ROW_NAME);
            p.circle_filled(pos2(x1 - 14.75, mid), 14.75, c(*rgb));
        }
        SettingsKind::Button { icon } => {
            let b = Rect::from_min_max(pos2(x0, r.top() + 3.0), pos2(x1, r.top() + 47.0));
            let response = area(ui, b, Sense::click(), 0);
            let fill = if response.is_pointer_button_down_on() { theme().button_pressed } else { theme().button };
            p.rect_filled(b, 8, c(fill));
            let font = regular(16.0);
            let icon_w = if icon.is_some() { 27.0 } else { 0.0 };
            let room = b.width() - icon_w;
            let w = label_fit::width(p, &row.label, &font).min(room);
            let left = b.center().x - (w + icon_w) / 2.0;
            if let Some(icon) = icon {
                let at = Rect::from_center_size(pos2(left + 10.5, b.center().y), vec2(36.0, 36.0));
                icons::draw_on(p, at, *icon, c(theme().button_text), c(fill));
            }
            let (at, ink) = (pos2(left + icon_w + w / 2.0, b.center().y), c(theme().button_text));
            if w < room {
                text(p, at - vec2(w / 2.0, 0.0), Align2::LEFT_CENTER, &row.label, font, theme().button_text);
            } else {
                label_fit::centred(p, at, &row.label, &font, ink, room, b.height());
            }
            if response.clicked() {
                let outcome = session.settings_button(row.control);
                show(ui, st, outcome);
            }
        }
        SettingsKind::Keys { text: keys, recording, clear: clearable } => {
            let room = share(keys.as_deref().unwrap_or_default(), 14.0, inner - 31.0);
            name(mid, room.label, ROW_NAME);
            if let Some(keys) = keys {
                let colour = if *recording { theme().accent1 } else { theme().settings_label };
                value_text(x1 - 31.0, mid, keys, 14.0, colour, room.value);
            }
            let SettingsControl::Shortcut { shortcut } = row.control else { return };
            let clear = Rect::from_center_size(pos2(x1 - 9.75, mid), vec2(23.0, 23.0));
            if *clearable && !recording {
                icons::draw_on(
                    p,
                    Rect::from_center_size(clear.center(), vec2(25.8, 25.8)),
                    Icon::ClearKeys,
                    c(theme().settings_track),
                    c(theme().settings_card),
                );
                if area(ui, clear.expand(6.0), Sense::click(), 1).clicked() {
                    let outcome = session.settings_clear_keys(shortcut);
                    show(ui, st, outcome);
                    return;
                }
            }
            let rest = Rect::from_min_max(r.min, pos2(clear.left() - 6.0, r.bottom()));
            if area(ui, rest, Sense::click(), 0).clicked() {
                session.settings_record_keys(shortcut);
            }
        }
    }
}

/// A choice row's list pushed over the cards: a way back, then its items.
fn picker(
    ui: &mut Ui,
    session: &Session,
    st: &mut SettingsUi,
    p: &egui::Painter,
    content: Rect,
    control: SettingsControl,
    free: bool,
) {
    let (x0, x1) = (content.left(), content.right());
    let choices = session.settings_choices(control);
    // the list scrolls when it is longer than the room (its way back with it)
    let height = 44.0 + choices.items.len() as f32 * (PICKER_ROW + 1.0) + TABS_BOTTOM;
    st.list_scroll =
        scroll_part(ui, st, (ScrollList::SettingsPicker, Part::Cards), content, st.list_scroll, height, free);
    let content = content.translate(vec2(0.0, -st.list_scroll));
    let head = Rect::from_min_size(content.min, vec2(content.width(), 44.0));
    icons::draw_on(
        p,
        Rect::from_center_size(pos2(x0 + 12.0, head.center().y), vec2(40.0, 40.0)),
        Icon::Back,
        c(theme().secondary_label),
        c(theme().background3),
    );
    text(
        p,
        pos2(x0 + 27.0, head.center().y),
        Align2::LEFT_CENTER,
        &choices.back,
        regular(17.0),
        theme().secondary_label,
    );
    let back = Rect::from_min_size(head.min, vec2(120.0, head.height()));
    if hit(ui, ui.scope_id().with("settings back"), back.intersect(p.clip_rect()), Sense::click()).clicked() {
        st.picker = None;
        st.list_scroll = 0.0;
        return;
    }
    let mut y = head.bottom();
    for (i, item) in choices.items.iter().enumerate() {
        let row = Rect::from_min_max(pos2(x0, y), pos2(x1, y + PICKER_ROW));
        let on = choices.chosen == Some(i as u32);
        p.rect_filled(row, 0, c(if on { theme().accent3 } else { theme().background3 }));
        text(p, pos2(x0 + 16.0, row.center().y), Align2::LEFT_CENTER, item, regular(16.0), theme().text);
        p.line_segment(
            [pos2(x0, row.bottom() + 0.5), pos2(x1, row.bottom() + 0.5)],
            Stroke::new(1.0, c(theme().background4)),
        );
        if hit(ui, ui.scope_id().with(("settings pick", i)), row.intersect(p.clip_rect()), Sense::click()).clicked() {
            session.settings_choose(control, i as u32);
            st.picker = None;
            st.list_scroll = 0.0;
        }
        y += PICKER_ROW + 1.0;
    }
}

/// The pressure curve page over the cards: the way back, the title, the square with its grid,
/// the line and its points, and Reset.
fn curve_page(ui: &mut Ui, session: &Session, st: &mut SettingsUi, p: &egui::Painter, area: Rect) {
    p.rect_filled(area, CornerRadius { ne: SHEET_RADIUS, ..CornerRadius::ZERO }, c(theme().background4));
    let x = area.left();
    let back_y = area.top() + CURVE_BACK_Y;
    icons::draw_on(
        p,
        Rect::from_center_size(pos2(x + 20.0, back_y), vec2(54.0, 54.0)),
        Icon::Back,
        c(theme().secondary_label),
        c(theme().background4),
    );
    text(p, pos2(x + 36.0, back_y), Align2::LEFT_CENTER, "Properties", regular(17.0), theme().secondary_label);
    let back = Rect::from_min_size(pos2(x, back_y - 22.0), vec2(140.0, 44.0));
    if hit(ui, ui.scope_id().with("curve back"), back, Sense::click()).clicked() {
        st.curve = false;
        st.curve_menu = None;
        return;
    }
    text(
        p,
        pos2(x + CURVE_TITLE_X, area.top() + CURVE_TITLE_Y),
        Align2::LEFT_CENTER,
        "Pressure Curve",
        semibold(17.5),
        theme().foreground,
    );
    let room = (area.height() - CURVE_TOP - CURVE_RESET_GAP - 44.0 - 20.0).max(80.0);
    let side = (area.width() - 2.0 * CURVE_MARGIN).min(room).max(80.0);
    let square = Rect::from_min_size(pos2(area.center().x - side / 2.0, area.top() + CURVE_TOP), vec2(side, side));
    for k in 1..4 {
        let t = k as f32 / 4.0;
        let colour = c(if k == 2 { theme().graph_middle } else { theme().graph_grid });
        let gx = square.left() + side * t;
        let gy = square.top() + side * t;
        p.line_segment([pos2(gx, square.top()), pos2(gx, square.bottom())], Stroke::new(1.0, colour));
        p.line_segment([pos2(square.left(), gy), pos2(square.right(), gy)], Stroke::new(1.0, colour));
    }
    p.rect_stroke(square, 0, Stroke::new(1.0, c(theme().graph_edge)), egui::StrokeKind::Middle);
    let view = session.pressure_curve();
    let to_screen = |px: f32, py: f32| pos2(square.left() + px * side, square.bottom() - py * side);
    let n = view.line.len().max(2) - 1;
    let line: Vec<Pos2> = view.line.iter().enumerate().map(|(i, &y)| to_screen(i as f32 / n as f32, y)).collect();
    p.add(egui::Shape::line(line, Stroke::new(1.0, c(theme().curve))));
    for (&px, &py) in view.xs.iter().zip(&view.ys) {
        let at = to_screen(px, py);
        let d = 5.0;
        p.add(egui::Shape::convex_polygon(
            vec![at + vec2(0.0, -d), at + vec2(d, 0.0), at + vec2(0.0, d), at + vec2(-d, 0.0)],
            c(theme().curve_point),
            Stroke::NONE,
        ));
    }
    let reach = CURVE_REACH / side;
    let unit = |at: Pos2| ((at.x - square.left()) / side, (square.bottom() - at.y) / side);
    let response = hit(ui, ui.scope_id().with("curve square"), square.expand(8.0), Sense::click_and_drag());
    if st.curve_menu.is_none() {
        if (response.drag_started() || (response.clicked() && st.curve_drag.is_none()))
            && let Some(at) = response.interact_pointer_pos()
        {
            let (ux, uy) = unit(at);
            let existed = session.pressure_curve_point_at(ux, uy, reach).is_some();
            if let Some(i) = session.pressure_curve_press(ux, uy, reach) {
                st.curve_drag = Some((i, false, existed));
            }
        }
        if response.dragged()
            && let (Some((i, _, existed)), Some(at)) = (st.curve_drag, response.interact_pointer_pos())
        {
            let (ux, uy) = unit(at);
            session.pressure_curve_move(i, ux, uy);
            st.curve_drag = Some((i, true, existed));
        }
        if response.clicked() || response.drag_stopped() {
            // a tap on a point (not a new one) opens its menu
            if let (Some((i, false, true)), Some(at)) = (st.curve_drag, response.interact_pointer_pos())
                && session.pressure_curve_can_delete(i)
            {
                st.curve_menu = Some((i, at));
            }
            st.curve_drag = None;
        }
    }
    let reset = Rect::from_min_max(
        pos2(square.left() - CURVE_RESET_OUT, square.bottom() + CURVE_RESET_GAP),
        pos2(square.right() + CURVE_RESET_OUT, square.bottom() + CURVE_RESET_GAP + 44.0),
    );
    p.rect_filled(reset, 8, c(theme().curve_reset));
    text(p, reset.center(), Align2::CENTER_CENTER, "Reset", regular(17.0), 0xFFFFFF);
    if hit(ui, ui.scope_id().with("curve reset"), reset, Sense::click()).clicked() {
        session.pressure_curve_reset();
        st.curve_menu = None;
    }
    if let Some((i, at)) = st.curve_menu {
        let groups = vec![vec![(i, "Delete".to_owned())]];
        let (picked, card) = crate::popovers::menu_above(ui, "curve point menu", at, 150.0, &groups);
        if let Some(i) = picked {
            session.pressure_curve_delete(i);
            st.curve_menu = None;
        } else if ui
            .input(|inp| inp.pointer.any_pressed() && inp.pointer.interact_pos().is_some_and(|q| !card.contains(q)))
        {
            st.curve_menu = None;
        }
    }
}
