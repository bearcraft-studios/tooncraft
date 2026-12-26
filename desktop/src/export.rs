//! The Export page: the title bar, the type's tabs on the left when the window is wide, the
//! column of cards (or a choice row's pushed list), the preview card with its frame slider, Cancel
//! and Export; then the progress overlay while the job runs, and the save dialog for what it made
//! (with an alert when it goes nowhere), the overlay again while it is copied there. What each row shows and does is the core's.
//!
//! The job runs on a thread of its own, as on Android: the window keeps drawing and its progress
//! moving, and Cancel closes the overlay at once (the thread stops at its next look, and the next
//! export waits for it).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, mpsc};

use crate::copy_out::Copying;
use crate::ui::theme;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use tooncraft_core::label_fit::{ROW_NAME, SEGMENTS_NAME, SLIDER_NAME};
use tooncraft_core::{
    ExportBox, ExportCard, ExportControl, ExportItem, ExportJobInfo, ExportJobKind, ExportPage, ExportResult,
    ExportRowKind, Session, export_layout, export_overlay, export_sizes, export_tabs,
};

/// What a job's thread says when it was called off.
const CALLED_OFF: &str = "called off";

use crate::icons::{self, Icon};
use crate::label_fit;
use crate::scroll::ScrollList;
use crate::ui::{bold, c, semibold};

/// The cards' inner margin, and the type list's rows' places.
const INSET: f32 = 11.25;
const LIST_BACK_Y: f32 = 26.0;
const LIST_TOP: f32 = 50.0;
/// A disabled row's opacity.
const DISABLED: f32 = 0.3;
/// A slider thumb's radius at rest.
const THUMB: f32 = 6.0;

/// An alert: its title, message and buttons (each with whether it is destructive).
type Alert = (String, String, Vec<(String, bool)>);

/// A job under way on its thread: how far it has got, and what it comes to.
struct Running {
    job: Arc<Job>,
    outcome: mpsc::Receiver<Result<ExportResult, String>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// What a job's thread and the page share: its steps done and in all, and whether it was called off.
#[derive(Debug, Default)]
struct Job {
    done: AtomicU32,
    steps: AtomicU32,
    cancelled: AtomicBool,
    /// A test's hold on its thread.
    #[cfg(test)]
    gate: Option<Arc<tests::Gate>>,
}

impl Job {
    /// How far it has got, 0..1.
    fn fraction(&self) -> f32 {
        self.done.load(Ordering::Acquire) as f32 / self.steps.load(Ordering::Acquire).max(1) as f32
    }

    /// Its thread's look before each step.
    fn called_off(&self) -> bool {
        #[cfg(test)]
        if let Some(gate) = &self.gate {
            gate.pass(self.done.load(Ordering::Acquire));
        }
        self.cancelled.load(Ordering::Acquire)
    }
}

/// The page's own state between frames.
#[derive(Default)]
pub struct ExportUi {
    pub open: bool,
    scroll: f32,
    picker: Option<ExportControl>,
    editing: Option<(ExportControl, String)>,
    dragging: Option<ExportControl>,
    /// The preview's picture as the core last made it, with its number.
    preview: Option<(u64, egui::TextureHandle)>,
    running: Option<Running>,
    /// A job called off whose thread hasn't ended yet: the next export waits for it.
    stopping: Option<std::thread::JoinHandle<()>>,
    /// What was made, waiting to be saved; and an alert (title, message, buttons).
    made: Option<ExportResult>,
    /// What was made being copied where the user said.
    copying: Option<Copying>,
    alert: Option<Alert>,
    /// For snapshots: the progress overlay shown at this fraction.
    pub shown_progress: Option<f32>,
    /// The hold a test puts on the jobs started.
    #[cfg(test)]
    gate: Option<Arc<tests::Gate>>,
}

impl ExportUi {
    /// Opens the page on the project as it is.
    /// How far the cards are scrolled (for tests).
    #[cfg(test)]
    pub(crate) fn scrolled(&self) -> f32 {
        self.scroll
    }

    pub fn open(&mut self, session: &Session) {
        session.export_open();
        self.opened();
    }

    /// Shows the page on the sheet the session has just opened.
    pub fn opened(&mut self) {
        let stopping = self.stopping.take();
        *self = ExportUi { open: true, stopping, ..ExportUi::default() };
    }

    /// Calls the job under way off: the overlay goes at once, its thread stops at its next look
    /// (and takes away what it wrote).
    fn cancel(&mut self, session: &Session) {
        if let Some(r) = self.running.take() {
            r.job.cancelled.store(true, Ordering::Release);
            session.export_cancel();
            self.stopping = r.thread;
        }
    }

    /// The copy of what was made, while it is under way.
    pub fn copying(&self) -> Option<&Copying> {
        self.copying.as_ref()
    }

    /// Whether an alert waits for an answer.
    pub fn asks(&self) -> bool {
        self.alert.is_some()
    }

    /// Looks whether the copy is over: saved, or why it couldn't be told, what was made kept for
    /// another try.
    pub fn look_at_copy(&mut self) {
        let Some(outcome) = self.copying.as_ref().and_then(Copying::over) else { return };
        self.copying = None;
        match outcome {
            Ok(()) => self.made = None,
            Err(reason) => {
                let told = tooncraft_core::ExportError::Write { reason }.to_string();
                self.alert = Some(("Export".into(), told, self.choices()));
            }
        }
    }

    /// The buttons to save what was made (again) or let it go.
    fn choices(&self) -> Vec<(String, bool)> {
        let Some(made) = self.made.clone() else { return vec![("OK".into(), false)] };
        // no gallery here: saved to a folder, or let go
        tooncraft_core::export_save_choices(made, false).into_iter().map(|c| (c.label, c.destructive)).collect()
    }

    /// The alert for what was made and went nowhere.
    fn unsaved(&mut self) {
        let o = export_overlay();
        self.alert = Some((o.unsaved_title, o.unsaved_message, self.choices()));
    }

    /// For snapshots: a choice row's list pushed.
    pub fn show_choices(&mut self, control: ExportControl) {
        self.picker = Some(control);
    }

    fn close(&mut self, session: &Session) {
        self.cancel(session);
        session.export_close();
        let stopping = self.stopping.take();
        *self = ExportUi { stopping, ..ExportUi::default() };
    }
}

fn text(p: &egui::Painter, at: Pos2, align: Align2, s: &str, font: FontId, colour: Color32) {
    p.text(at, align, s, font, colour);
}

fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

fn faded(hex: u32, enabled: bool) -> Color32 {
    if enabled { c(hex) } else { c(hex).gamma_multiply(DISABLED) }
}

fn hit(ui: &Ui, id: egui::Id, rect: Rect, sense: Sense) -> egui::Response {
    egui::Area::new(id)
        .constrain(false)
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .show(ui.ctx(), |ui| ui.allocate_rect(rect, sense))
        .inner
}

/// The folder jobs write into: emptied first.
fn work_folder() -> PathBuf {
    let dir = std::env::temp_dir().join("tooncraft-export");
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// The one file what was made is saved as (a sequence's folder: the zip the job made of it), and
/// the name offered for it.
fn file_of(made: &ExportResult) -> (String, String) {
    if made.folder {
        (zip_of(made), format!("{}.zip", made.file_name))
    } else {
        (made.path.clone(), made.file_name.clone())
    }
}

/// Asks where to save what was made; none when the dialog was closed.
fn ask_where(name: &str) -> Option<PathBuf> {
    // the dialog offers the export's own type (its ending added to a name typed without it), and
    // the path it gives always ends so: the file saved is of its kind whatever was typed
    let kind = tooncraft_core::export_save_type(name);
    let mut dialog = rfd::FileDialog::new().set_title("Save Export").set_file_name(name);
    if let Some(t) = &kind {
        dialog = dialog.add_filter(&t.label, &[t.ending.as_str()]);
    }
    let chosen = dialog.save_file()?;
    Some(match &kind {
        Some(t) => tooncraft_core::export_save_path(&chosen, &t.ending),
        None => chosen,
    })
}

/// Draws the page over `screen`; false once it is closed.
pub fn page(ui: &mut Ui, session: &Arc<Session>, st: &mut ExportUi) -> bool {
    let screen = ui.max_rect();
    let p = ui.painter().clone();
    p.rect_filled(screen, 0, c(theme().background3));
    // everything under the page is out of reach
    crate::ui::sink(ui, ui.scope_id().with("export sink"), screen);
    let sizes = export_sizes();
    let bar = Rect::from_min_size(screen.min, vec2(screen.width(), sizes.bar));
    p.rect_filled(bar, 0, c(theme().background2));
    text(
        &p,
        pos2(screen.left() + 30.0, screen.top() + 44.5),
        Align2::LEFT_CENTER,
        "Export",
        semibold(35.0),
        c(theme().foreground),
    );
    // the wide layout's file types (MP4 | MOV, the picture formats) in a column of their own
    let file_types = session.export_file_types();
    let l = export_layout(screen.width(), screen.height(), session.export_aspect(), file_types.is_some());
    let at = |x: f32, y: f32| pos2(screen.left() + x, screen.top() + y);
    if !l.compact {
        tabs(ui, session, st, &p, screen);
        if let Some(types) = file_types.filter(|_| l.types_w > 0.0) {
            file_type_column(ui, session, st, &p, screen, &l, &types);
        }
    }
    let column =
        Rect::from_min_max(at(l.column_x, l.top), pos2(screen.left() + l.column_x + l.column_w, screen.bottom()));
    let page = session.export_page(l.compact);
    if let Some(control) = st.picker {
        let list = Rect::from_min_max(at(l.column_x - 1.0, sizes.bar), pos2(column.right() + 7.5, screen.bottom()));
        picker(ui, session, st, &p, list, control);
    } else {
        cards(ui, session, st, &p, &page, column);
    }
    preview(ui, session, st, &p, screen, &l);
    // Cancel and Export
    let cancel = Rect::from_min_size(at(l.cancel_x, l.buttons_y), vec2(l.cancel_w, 44.0));
    let export = Rect::from_min_size(at(l.export_x, l.buttons_y), vec2(l.export_w, 44.0));
    p.rect_filled(cancel, 10, c(theme().search));
    text(&p, cancel.center(), Align2::CENTER_CENTER, "Cancel", regular(18.0), c(theme().foreground));
    p.rect_filled(export, 10, faded(theme().chosen, page.can_export));
    text(&p, export.center(), Align2::CENTER_CENTER, "Export", regular(18.0), faded(0xFFFFFF, page.can_export));
    let busy = st.running.is_some() || st.copying.is_some() || st.alert.is_some();
    if !busy && hit(ui, ui.scope_id().with("export cancel"), cancel, Sense::click()).clicked() {
        st.close(session);
        return false;
    }
    if !busy && page.can_export && hit(ui, ui.scope_id().with("export go"), export, Sense::click()).clicked() {
        start(session, st);
    }
    if !busy && st.editing.is_none() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        if st.picker.is_some() {
            st.picker = None;
        } else {
            st.close(session);
            return false;
        }
    }
    run(ui, st);
    if st.running.is_some() || st.copying.is_some() || st.shown_progress.is_some() {
        progress(ui, session, st, screen);
    }
    if let Some((title, message, buttons)) = st.alert.clone() {
        let labels: Vec<(&str, bool)> = buttons.iter().map(|(l, d)| (l.as_str(), *d)).collect();
        if let Some(i) = crate::projects::top_alert(ui, screen, &title, &message, &labels) {
            st.alert = None;
            if buttons.len() > 1 && i == 0 {
                // Save: the dialog again
                offer(st);
            } else {
                st.made = None;
            }
        }
    }
    true
}

/// Starts the job with the sheet's settings, on a thread of its own (after the one called off
/// before, if it is still stopping).
fn start(session: &Arc<Session>, st: &mut ExportUi) {
    let job = Arc::new(Job {
        #[cfg(test)]
        gate: st.gate.clone(),
        ..Job::default()
    });
    let (tell, outcome) = mpsc::channel();
    let before = st.stopping.take();
    let (s, j) = (Arc::clone(session), Arc::clone(&job));
    let spawned = std::thread::Builder::new().name("export".into()).spawn(move || {
        if let Some(t) = before {
            let _ = t.join();
        }
        // (the last export's copy, called off, may still be reading it)
        crate::copy_out::wait_for_called_off();
        let made = export(&s, &j);
        // called off: nothing told (the overlay went already)
        if j.called_off() {
            s.export_cancel();
            return;
        }
        if let Err(why) = &made {
            s.export_broke_off(why);
        }
        let _ = tell.send(made);
    });
    match spawned {
        Ok(thread) => st.running = Some(Running { job, outcome, thread: Some(thread) }),
        Err(e) => st.alert = Some(("Export".into(), e.to_string(), vec![("OK".into(), false)])),
    }
}

/// The job, on its thread: started in a fresh folder, its steps done (a movie's frames through the
/// system's encoder), and finished; what it made.
fn export(session: &Session, job: &Job) -> Result<ExportResult, String> {
    let folder = work_folder();
    let info = session.export_start(folder.to_string_lossy().into_owned()).map_err(|e| e.to_string())?;
    if job.called_off() {
        return Err(CALLED_OFF.into());
    }
    job.steps.store(info.steps.max(1), Ordering::Release);
    let temp = folder.join("encoded.mp4");
    let made = steps(session, job, &info, &temp);
    let _ = std::fs::remove_file(&temp);
    made?;
    let made = session.export_finish().map_err(|e| e.to_string())?;
    if made.folder {
        tooncraft_core::zip_folder(made.path.clone(), zip_of(&made)).map_err(|e| e.to_string())?;
    }
    Ok(made)
}

/// The one file a sequence's folder is saved as, made beside it by the job.
fn zip_of(made: &ExportResult) -> String {
    format!("{}.zip", made.path)
}

/// The movie's sound, when it has some, as 16-bit samples.
fn sound_of(session: &Session) -> Option<Vec<i16>> {
    session.export_audio().map(|a| a.samples.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect())
}

/// Does the job's steps, looking before each whether it was called off.
fn steps(session: &Session, job: &Job, info: &ExportJobInfo, temp: &Path) -> Result<(), String> {
    match info.kind {
        ExportJobKind::Files => {
            loop {
                if job.called_off() {
                    return Err(CALLED_OFF.into());
                }
                let p = session.export_step().map_err(|e| e.to_string())?;
                job.done.store(p.done, Ordering::Release);
                if p.done >= p.steps {
                    break;
                }
            }
            // a movie made here (ProRes) with sound: the sound through the system's encoder
            if info.audio
                && let Some(sound) = sound_of(session)
            {
                crate::video::sound_alone(temp, sound)?;
                session.export_audio_rewrap(temp.to_string_lossy().into_owned()).map_err(|e| e.to_string())?;
            }
        }
        ExportJobKind::Video => {
            // the movie's sound, when it has some, through the system's encoder beside the pictures
            let mut w =
                crate::video::Writer::new(temp, info.width, info.height, info.fps, info.bit_rate, sound_of(session))?;
            for i in 0..info.steps {
                if job.called_off() {
                    return Err(CALLED_OFF.into());
                }
                let frame = session.export_video_frame(i, true).ok_or("a frame couldn't be drawn")?;
                w.frame(&frame)?;
                job.done.store(i + 1, Ordering::Release);
            }
            w.finish()?;
            session.export_video_rewrap(temp.to_string_lossy().into_owned()).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Looks each frame whether the job has ended; when it has, offers to save what it made (or tells
/// what went wrong), and the same for its copy.
fn run(ui: &Ui, st: &mut ExportUi) {
    st.look_at_copy();
    if st.copying.is_some() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
    }
    let Some(r) = st.running.as_mut() else { return };
    // the bar moves while the thread works
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
    let outcome = match r.outcome.try_recv() {
        Ok(o) => o,
        Err(mpsc::TryRecvError::Empty) => return,
        Err(mpsc::TryRecvError::Disconnected) => Err("the export stopped".into()),
    };
    if let Some(t) = r.thread.take() {
        let _ = t.join();
    }
    st.running = None;
    match outcome {
        Ok(made) => {
            st.made = Some(made);
            offer(st);
        }
        Err(e) => st.alert = Some(("Export".into(), e, vec![("OK".into(), false)])),
    }
}

/// The save dialog for what was made; when it is closed without saving, the alert.
fn offer(st: &mut ExportUi) {
    let Some((_, name)) = st.made.as_ref().map(file_of) else { return };
    match ask_where(&name) {
        Some(to) => save_to(st, to),
        None => st.unsaved(),
    }
}

/// What was made copied to `to`, on a thread of its own under the overlay.
fn save_to(st: &mut ExportUi, to: PathBuf) {
    let Some((from, _)) = st.made.as_ref().map(file_of) else { return };
    st.copying = Some(Copying::start(from.into(), to));
}

/// The overlay while a job runs: the title, the bar, Cancel (which closes it at once).
fn progress(ui: &mut Ui, session: &Session, st: &mut ExportUi, screen: Rect) {
    let copied = st.copying.as_ref().map_or(0.0, Copying::fraction);
    let fraction = st.shown_progress.unwrap_or_else(|| st.running.as_ref().map_or(copied, |r| r.job.fraction()));
    let title = export_overlay().title;
    if progress_sheet(ui, screen, &title, Some(fraction), true) {
        // the copy called off: nothing of it left, what was made still to be saved or let go
        if st.copying.take().is_some() {
            st.unsaved();
        }
        st.cancel(session);
        st.shown_progress = None;
    }
}

/// The progress sheet over `screen`: `title`, the bar filled to `fraction` (none: no bar, the
/// title in the middle), and Cancel when `cancellable`. Whether Cancel was pressed.
pub fn progress_sheet(ui: &mut Ui, screen: Rect, title: &str, fraction: Option<f32>, cancellable: bool) -> bool {
    let o = export_overlay();
    let layer = egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("progress sheet"));
    let p = ui.ctx().layer_painter(layer);
    p.rect_filled(screen, 0, c(theme().background2));
    hit(ui, ui.scope_id().with("progress sink"), screen, Sense::click_and_drag());
    let mid = screen.center();
    let above = if fraction.is_some() { o.title_above } else { 0.0 };
    text(&p, pos2(mid.x, mid.y - above), Align2::CENTER_CENTER, title, bold(40.0), c(theme().foreground));
    if let Some(fraction) = fraction {
        let track = Rect::from_min_max(
            pos2(screen.left() + o.bar_inset, mid.y - o.bar_height / 2.0),
            pos2(screen.right() - o.bar_inset, mid.y + o.bar_height / 2.0),
        );
        p.rect_filled(track, 2, c(theme().progress_track));
        let filled = Rect::from_min_max(
            track.min,
            pos2(track.left() + track.width() * fraction.clamp(0.0, 1.0), track.bottom()),
        );
        p.rect_filled(filled, 2, c(theme().accent1));
    }
    if !cancellable {
        return false;
    }
    let button = Rect::from_center_size(pos2(mid.x, mid.y + o.cancel_below), vec2(o.cancel_w, o.cancel_h));
    p.rect_filled(button, o.cancel_radius, c(theme().foreground).gamma_multiply(0.1));
    let colour = c(theme().foreground).gamma_multiply(0.4);
    let label_w = p.layout_no_wrap(o.cancel.clone(), bold(25.0), colour).size().x;
    let left = button.center().x - (label_w + 30.0) / 2.0;
    icons::draw(
        &p,
        Rect::from_center_size(pos2(left + 12.0, button.center().y), vec2(30.0, 30.0)),
        Icon::Cross,
        colour,
    );
    text(&p, pos2(left + 30.0, button.center().y), Align2::LEFT_CENTER, &o.cancel, bold(25.0), colour);
    let area = egui::Area::new(ui.scope_id().with("progress cancel"))
        .constrain(false)
        .order(egui::Order::Tooltip)
        .fixed_pos(button.min);
    area.show(ui.ctx(), |ui| ui.allocate_rect(button, Sense::click()).clicked()).inner
}

/// The wide layout's list of types.
fn tabs(ui: &mut Ui, session: &Session, st: &mut ExportUi, p: &egui::Painter, screen: Rect) {
    let sizes = export_sizes();
    let current = session.export_tab();
    for (i, t) in export_tabs().iter().enumerate() {
        let y = screen.top() + sizes.bar + 11.0 + i as f32 * sizes.tab_row;
        let row = Rect::from_min_max(
            pos2(screen.left() + 12.0, y),
            pos2(screen.left() + sizes.tabs_w - 12.0, y + sizes.tab_row),
        );
        let on = t.tab == current;
        // the chosen type on the accent
        if on {
            p.rect_filled(row, 8, c(theme().accent2));
        }
        let colour = if on { c(theme().foreground) } else { c(theme().foreground).gamma_multiply(0.5) };
        let under = c(if on { theme().accent2 } else { theme().background3 });
        icons::draw_on(
            p,
            Rect::from_center_size(pos2(row.left() + 25.0, row.center().y), vec2(40.0, 40.0)),
            t.icon,
            colour,
            under,
        );
        text(p, pos2(row.left() + 55.0, row.center().y), Align2::LEFT_CENTER, &t.label, bold(19.0), colour);
        if hit(ui, ui.scope_id().with(("export tab", i)), row, Sense::click()).clicked() && !on {
            session.set_export_tab(t.tab);
            st.picker = None;
            st.scroll = 0.0;
        }
    }
}

/// The wide layout's column of the tab's file types: a chip each, the chosen one on the accent.
fn file_type_column(
    ui: &mut Ui,
    session: &Session,
    st: &mut ExportUi,
    p: &egui::Painter,
    screen: Rect,
    l: &tooncraft_core::ExportLayout,
    types: &tooncraft_core::ExportChoices,
) {
    let sizes = export_sizes();
    for (i, label) in types.items.iter().enumerate() {
        let on = types.chosen == Some(i as u32);
        let y = screen.top() + l.types_top + i as f32 * sizes.type_row;
        let chip = Rect::from_min_size(
            pos2(screen.left() + l.types_x, y + sizes.type_chip_inset),
            vec2(l.types_w, sizes.type_row - 2.0 * sizes.type_chip_inset),
        );
        if on {
            p.rect_filled(chip, 8, c(theme().accent2));
        }
        let colour = if on { c(theme().foreground) } else { c(theme().foreground).gamma_multiply(0.5) };
        let at = pos2(chip.left() + sizes.type_text_x, chip.center().y);
        text(p, at, Align2::LEFT_CENTER, label, regular(sizes.type_text), colour);
        if hit(ui, ui.scope_id().with(("export file type", i)), chip, Sense::click()).clicked() && !on {
            session.export_choose(tooncraft_core::ExportControl::FileType, i as u32);
            st.picker = None;
        }
    }
}

fn cards(ui: &mut Ui, session: &Session, st: &mut ExportUi, p: &egui::Painter, page: &ExportPage, column: Rect) {
    let most = page.height - column.height() + 80.0;
    // the wheel over the cards (the page's own sink lies over its layer, so the pointer is checked
    // against the column itself), not while the progress or an alert shows
    let over = ui.input(|i| i.pointer.hover_pos()).is_some_and(|at| column.contains(at));
    let free = st.running.is_none() && st.alert.is_none();
    st.scroll = crate::scroll::list(ScrollList::ExportCards, column, most, over && free).show(ui, st.scroll);
    let pc = p.with_clip_rect(column);
    let mut y = column.top() - st.scroll;
    for (k, card) in page.cards.iter().enumerate() {
        let r = Rect::from_min_max(pos2(column.left(), y), pos2(column.right(), y + card.height));
        if r.bottom() > column.top() && r.top() < column.bottom() {
            draw_card(ui, session, st, &pc, card, r, column, k);
        }
        y += card.height + export_sizes().card_gap;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_card(
    ui: &mut Ui,
    session: &Session,
    st: &mut ExportUi,
    p: &egui::Painter,
    card: &ExportCard,
    r: Rect,
    clip: Rect,
    k: usize,
) {
    p.rect_filled(r, 10, c(theme().settings_card));
    let (x0, x1) = (r.left() + INSET, r.right() - INSET);
    if let Some(title) = &card.title {
        text(
            p,
            pos2(x0, r.top() + export_sizes().title_y),
            Align2::LEFT_CENTER,
            title,
            semibold(16.0),
            c(theme().settings_label),
        );
    }
    let mut y = r.top() + card.top;
    for (n, row) in card.rows.iter().enumerate() {
        let rr = Rect::from_min_max(pos2(r.left(), y), pos2(r.right(), y + row.height));
        if rr.bottom() > clip.top() && rr.top() < clip.bottom() {
            draw_row(ui, session, st, p, row, rr, (x0, x1), clip, (k, n));
        }
        y += row.height;
    }
}

/// Where a slider's thumb sits for `pos` (0..1): its edge meets the track's ends.
fn thumb_x(x0: f32, x1: f32, pos: f32) -> f32 {
    x0 + THUMB + (x1 - x0 - 2.0 * THUMB).max(0.0) * pos
}

/// A field typed into in place over `rect`; once left, the text to keep (none when Escape left it).
fn field(
    ui: &mut Ui,
    id: egui::Id,
    rect: Rect,
    typed: &mut String,
    font: FontId,
    align: Align2,
) -> Option<Option<String>> {
    let mut done = None;
    egui::Area::new(id).constrain(false).order(egui::Order::Tooltip).fixed_pos(rect.min).show(ui.ctx(), |ui| {
        let edit = ui.add_sized(
            rect.size(),
            egui::TextEdit::singleline(typed)
                .font(font)
                .align(align)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .text_color(c(theme().text)),
        );
        match crate::ui::typing(ui, &edit, typed) {
            crate::ui::Typed::Going => {}
            crate::ui::Typed::Kept => done = Some(Some(typed.clone())),
            crate::ui::Typed::Escaped => done = Some(None),
        }
    });
    done
}

/// A row's name from `left` and its value ending at `right` (each a place and its middle), both whole.
fn name_and_value(
    p: &egui::Painter,
    left: (f32, f32),
    right: (f32, f32),
    (label, font, ink): (&str, &FontId, Color32),
    (value, size, colour): (&str, f32, Color32),
    height: f32,
) {
    let room = label_fit::share(p, right.0 - left.0, (label, font), (value, &regular(size)));
    label_fit::name(p, left.into(), label, font, ink, room.label, height);
    label_fit::value(p, right.into(), value, &regular(size), colour, room.value, ROW_NAME);
}

#[allow(clippy::too_many_arguments)]
fn draw_row(
    ui: &mut Ui,
    session: &Session,
    st: &mut ExportUi,
    p: &egui::Painter,
    row: &ExportItem,
    r: Rect,
    (x0, x1): (f32, f32),
    clip: Rect,
    key: (usize, usize),
) {
    let id = ui.scope_id().with(("export row", key));
    let on = row.enabled;
    let area = |ui: &Ui, rect: Rect, sense: Sense, n: usize| hit(ui, id.with(n), rect.intersect(clip), sense);
    let label_font = crate::ui::medium(14.0);
    let ink = faded(theme().settings_label, on);
    let mid = r.center().y;
    match &row.kind {
        ExportRowKind::Choice { value } => {
            name_and_value(
                p,
                (x0, mid),
                (x1 - 22.5, mid),
                (&row.label, &label_font, ink),
                (value, 16.1, faded(theme().foreground, on)),
                ROW_NAME,
            );
            let chevron = Rect::from_center_size(pos2(x1 - 6.75, mid), vec2(25.0, 25.0));
            icons::draw_on(p, chevron, Icon::Chevron, faded(theme().foreground, on), c(theme().settings_card));
            if on && area(ui, r, Sense::click(), 0).clicked() {
                st.picker = Some(row.control);
            }
        }
        ExportRowKind::Toggle { on: value } => {
            // a long label wraps beside the switch
            let galley =
                p.layout(row.label.clone(), label_font, faded(theme().settings_label, on), x1 - x0 - 51.0 - 12.0);
            p.galley(pos2(x0, mid - galley.size().y / 2.0), galley, faded(theme().settings_label, on));
            let sw = Rect::from_min_size(pos2(x1 - 51.0, mid - 15.5), vec2(51.0, 31.0));
            p.rect_filled(sw, 15.5, faded(if *value { theme().accent1 } else { theme().toggle_off }, on));
            let kx = if *value { sw.right() - 15.5 } else { sw.left() + 15.5 };
            p.circle_filled(pos2(kx, sw.center().y), 13.5, faded(0xFFFFFF, on));
            if on && area(ui, r, Sense::click(), 0).clicked() {
                session.export_toggle(row.control, !value);
            }
        }
        ExportRowKind::Slider { position, text: value, title } => {
            let font = if *title { semibold(16.0) } else { label_font };
            let (left, right) = ((x0, r.top() + 23.0), (x1, r.top() + 21.25));
            name_and_value(p, left, right, (&row.label, &font, ink), (value, 14.0, ink), SLIDER_NAME);
            let ty = r.top() + 43.5;
            let mut pos = position.clamp(0.0, 1.0);
            if on {
                let response = area(ui, r, Sense::click_and_drag(), 0);
                // (a press going up or down scrolls the cards: the slider stays)
                let across = crate::scroll::across(ui.ctx());
                if ((response.dragged() && across) || response.clicked())
                    && let Some(at) = response.interact_pointer_pos()
                {
                    pos = ((at.x - x0 - THUMB) / (x1 - x0 - 2.0 * THUMB).max(1.0)).clamp(0.0, 1.0);
                    session.export_slider(row.control, pos);
                }
                st.dragging = if response.dragged() && across {
                    Some(row.control)
                } else {
                    st.dragging.filter(|c| *c != row.control)
                };
            }
            let track = Rect::from_min_max(pos2(x0, ty - 2.0), pos2(x1, ty + 2.0));
            let tx = thumb_x(x0, x1, pos);
            p.rect_filled(track, 2, faded(theme().settings_track, on));
            p.rect_filled(Rect::from_min_max(track.min, pos2(tx, track.bottom())), 2, faded(theme().slider_fill, on));
            let radius = if st.dragging == Some(row.control) { 15.0 } else { THUMB };
            p.circle_filled(pos2(tx, ty), radius, faded(theme().thumb, on));
        }
        ExportRowKind::Segments { labels, chosen, labelled } => {
            let seg = if *labelled {
                label_fit::name(p, pos2(x0, r.top() + 19.75), &row.label, &label_font, ink, x1 - x0, SEGMENTS_NAME);
                Rect::from_min_max(pos2(x0, r.top() + 36.25), pos2(x1, r.top() + 68.25))
            } else {
                Rect::from_min_max(pos2(x0, mid - 16.0), pos2(x1, mid + 16.0))
            };
            p.rect_filled(seg, 8, c(theme().segment_track));
            let w = seg.width() / labels.len().max(1) as f32;
            for (i, l) in labels.iter().enumerate() {
                let part = Rect::from_min_size(pos2(seg.left() + i as f32 * w, seg.top()), vec2(w, seg.height()));
                if i == *chosen as usize {
                    p.rect_filled(part.shrink(2.0), 6, c(theme().segment_selected));
                }
                label_fit::segment(p, part, l, &regular(13.3), c(theme().text));
                if on && area(ui, part, Sense::click(), i + 1).clicked() {
                    session.export_segment(row.control, i as u32);
                }
            }
        }
        ExportRowKind::Name { text: value } => {
            let rect = Rect::from_min_max(pos2(x0, mid - 13.0), pos2(x1, mid + 13.0));
            let editing = st.editing.as_ref().is_some_and(|(c, _)| *c == row.control);
            if editing {
                let mut done = None;
                if let Some((_, typed)) = st.editing.as_mut() {
                    done = field(ui, id.with("name"), rect, typed, regular(20.0), Align2::LEFT_CENTER);
                }
                if let Some(typed) = done {
                    if let Some(typed) = typed {
                        session.export_text(row.control, typed);
                    }
                    st.editing = None;
                }
            } else {
                text(p, pos2(x0, mid), Align2::LEFT_CENTER, value, regular(20.0), c(theme().text));
                if area(ui, r, Sense::click(), 0).clicked() {
                    st.editing = Some((row.control, value.clone()));
                }
            }
        }
        ExportRowKind::Boxes { boxes } => {
            let sizes = export_sizes();
            let n = boxes.len().max(1) as f32;
            let w = (x1 - x0 - sizes.box_gap * (n - 1.0)) / n;
            for (i, b) in boxes.iter().enumerate() {
                let left = x0 + i as f32 * (w + sizes.box_gap);
                let rect = Rect::from_min_max(
                    pos2(left, mid - sizes.box_height / 2.0),
                    pos2(left + w, mid + sizes.box_height / 2.0),
                );
                draw_box(ui, session, st, p, b, rect, id.with(i), clip);
            }
        }
        ExportRowKind::Value { text: value } => {
            name_and_value(
                p,
                (x0, mid),
                (x1, mid),
                (&row.label, &label_font, ink),
                (value, 14.0, c(theme().value)),
                ROW_NAME,
            );
        }
        ExportRowKind::Field { text: value } => {
            let room = label_fit::share(p, x1 - x0, (&row.label, &label_font), (value, &regular(14.0)));
            // the value typed into on the right, past the label
            let rect = Rect::from_min_max(pos2(x0 + (x1 - x0) * 0.4, mid - 13.0), pos2(x1, mid + 13.0));
            let editing = st.editing.as_ref().is_some_and(|(c, _)| *c == row.control);
            let beside = if editing { room.label.min(rect.left() - x0) } else { room.label };
            label_fit::name(p, pos2(x0, mid), &row.label, &label_font, ink, beside, ROW_NAME);
            if editing {
                let mut done = None;
                if let Some((_, typed)) = st.editing.as_mut() {
                    done = field(ui, id.with("field"), rect, typed, regular(14.0), Align2::RIGHT_CENTER);
                }
                if let Some(typed) = done {
                    if let Some(typed) = typed {
                        session.export_text(row.control, typed);
                    }
                    st.editing = None;
                }
            } else {
                label_fit::value(p, pos2(x1, mid), value, &regular(14.0), c(theme().text), room.value, ROW_NAME);
                if on && area(ui, r, Sense::click(), 0).clicked() {
                    st.editing = Some((row.control, value.clone()));
                }
            }
        }
        ExportRowKind::Button => {
            let b = Rect::from_min_max(pos2(x0, r.top() + 3.0), pos2(x1, r.top() + 47.0));
            let response = area(ui, b, Sense::click(), 0);
            let fill = if response.is_pointer_button_down_on() { theme().row } else { theme().search };
            p.rect_filled(b, 8, c(fill));
            text(p, b.center(), Align2::CENTER_CENTER, &row.label, regular(16.0), c(theme().button_text));
            if response.clicked() && row.control == ExportControl::Reset {
                session.export_reset();
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_box(
    ui: &mut Ui,
    session: &Session,
    st: &mut ExportUi,
    p: &egui::Painter,
    b: &ExportBox,
    rect: Rect,
    id: egui::Id,
    clip: Rect,
) {
    p.rect_filled(rect, 8, c(theme().search));
    p.rect_stroke(rect, 8, Stroke::new(1.0, c(theme().box_edge)), StrokeKind::Inside);
    text(
        p,
        pos2(rect.left() + 6.25, rect.center().y),
        Align2::LEFT_CENTER,
        &b.label,
        regular(14.0),
        c(theme().box_label),
    );
    let value =
        Rect::from_min_max(pos2(rect.center().x, rect.top() + 4.0), pos2(rect.right() - 6.75, rect.bottom() - 4.0));
    let editing = st.editing.as_ref().is_some_and(|(c, _)| *c == b.control);
    if editing {
        let mut done = None;
        if let Some((_, typed)) = st.editing.as_mut() {
            done = field(ui, id.with("field"), value, typed, regular(14.0), Align2::RIGHT_CENTER);
        }
        if let Some(typed) = done {
            if let Some(typed) = typed {
                session.export_text(b.control, typed);
            }
            st.editing = None;
        }
    } else {
        text(p, pos2(value.right(), rect.center().y), Align2::RIGHT_CENTER, &b.text, regular(14.0), c(theme().text));
        if hit(ui, id, rect.intersect(clip), Sense::click()).clicked() {
            st.editing = Some((b.control, b.text.clone()));
        }
    }
}

/// A choice row's list pushed over the column: the way back, then its items.
fn picker(ui: &mut Ui, session: &Session, st: &mut ExportUi, p: &egui::Painter, area: Rect, control: ExportControl) {
    let choices = session.export_choices(control);
    let sizes = export_sizes();
    let (x0, x1) = (area.left(), area.right());
    let back_y = area.top() + LIST_BACK_Y;
    icons::draw_on(
        p,
        Rect::from_center_size(pos2(x0 + 14.0, back_y), vec2(40.0, 40.0)),
        Icon::Back,
        c(theme().secondary_label),
        c(theme().background3),
    );
    text(p, pos2(x0 + 30.0, back_y), Align2::LEFT_CENTER, &choices.back, regular(17.0), c(theme().secondary_label));
    let back = Rect::from_min_size(pos2(x0, back_y - 22.0), vec2(140.0, 44.0));
    if hit(ui, ui.scope_id().with("export back"), back, Sense::click()).clicked() {
        st.picker = None;
        return;
    }
    let mut y = area.top() + LIST_TOP;
    for (i, label) in choices.items.iter().enumerate() {
        let row = Rect::from_min_max(pos2(x0, y), pos2(x1, y + sizes.list_row));
        let on = choices.chosen == Some(i as u32);
        let fill = if on { theme().accent3 } else { theme().background3 };
        p.rect_filled(row, 0, c(fill));
        let mut label_x = x0 + 16.0;
        if let Some(icon) = choices.icons.get(i) {
            icons::draw_on(
                p,
                Rect::from_center_size(pos2(x0 + 38.0, row.center().y), vec2(36.0, 36.0)),
                *icon,
                c(theme().text),
                c(fill),
            );
            label_x = x0 + 66.0;
        }
        text(p, pos2(label_x, row.center().y), Align2::LEFT_CENTER, label, regular(16.0), c(theme().text));
        p.line_segment(
            [pos2(x0, row.bottom() + 0.5), pos2(x1, row.bottom() + 0.5)],
            Stroke::new(1.0, c(theme().background4)),
        );
        if hit(ui, ui.scope_id().with(("export pick", i)), row, Sense::click()).clicked() {
            session.export_choose(control, i as u32);
            st.picker = None;
            if control == ExportControl::ExportType {
                st.scroll = 0.0;
            }
        }
        y += sizes.list_row + 1.0;
    }
}

/// The preview card: the frame, its label and number, the slider.
fn preview(
    ui: &mut Ui,
    session: &Session,
    st: &mut ExportUi,
    p: &egui::Painter,
    screen: Rect,
    l: &tooncraft_core::ExportLayout,
) {
    let at = |x: f32, y: f32| pos2(screen.left() + x, screen.top() + y);
    let card = Rect::from_min_size(at(l.preview_x, l.top), vec2(l.preview_w, l.preview_h));
    p.rect_filled(card, 10, c(theme().settings_card));
    let picture = Rect::from_min_size(at(l.picture_x, l.picture_y), vec2(l.picture_w, l.picture_h));
    // a checker under the frame, for its clear parts
    let cell = 8.0;
    p.rect_filled(picture, 0, c(0xFFFFFF));
    let (cols, rows) = ((picture.width() / cell).ceil() as i32, (picture.height() / cell).ceil() as i32);
    for j in 0..rows {
        for i in 0..cols {
            if (i + j) % 2 == 1 {
                let r = Rect::from_min_size(
                    pos2(picture.left() + i as f32 * cell, picture.top() + j as f32 * cell),
                    vec2(cell, cell),
                )
                .intersect(picture);
                p.rect_filled(r, 0, c(0xE0E0E0));
            }
        }
    }
    let frame = session.export_preview_frame();
    let ppp = ui.ctx().pixels_per_point();
    let (pw, ph) = ((picture.width() * ppp).round().max(1.0) as u32, (picture.height() * ppp).round().max(1.0) as u32);
    // the core draws it away from this thread: what it made last shows meanwhile
    let known = st.preview.as_ref().map_or(0, |(n, _)| *n);
    let shown = session.export_preview_shown(pw, ph, known);
    if let Some(t) = shown.picture {
        let image = egui::ColorImage::from_rgba_premultiplied([t.width as usize, t.height as usize], &t.pixels);
        let texture = ui.ctx().load_texture("export preview", image, egui::TextureOptions::LINEAR);
        st.preview = Some((shown.number, texture));
    }
    if !shown.current {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(40));
    }
    if let Some((_, texture)) = &st.preview {
        p.image(texture.id(), picture, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
    let (x0, x1) = (card.left() + 18.0, card.right() - 18.0);
    text(
        p,
        pos2(x0 + 1.0, screen.top() + l.frame_label_y),
        Align2::LEFT_CENTER,
        "Frame",
        regular(14.0),
        c(theme().settings_label),
    );
    text(
        p,
        pos2(x1 - 1.0, screen.top() + l.frame_label_y - 2.0),
        Align2::RIGHT_CENTER,
        &frame.frame.to_string(),
        regular(14.0),
        c(theme().settings_label),
    );
    let ty = screen.top() + l.frame_slider_y;
    let track = Rect::from_min_max(pos2(x0, ty - 2.0), pos2(x1, ty + 2.0));
    p.rect_filled(track, 2, c(theme().settings_track));
    let pos = if frame.frames > 1 { (frame.frame - 1) as f32 / (frame.frames - 1) as f32 } else { 0.0 };
    let tx = thumb_x(x0, x1, pos);
    p.circle_filled(pos2(tx, ty), THUMB, c(theme().thumb));
    let slider = Rect::from_min_max(pos2(x0, ty - 15.0), pos2(x1, ty + 15.0));
    let response = hit(ui, ui.scope_id().with("export frame"), slider, Sense::click_and_drag());
    if (response.dragged() || response.clicked())
        && let Some(at) = response.interact_pointer_pos()
    {
        let t = ((at.x - x0 - THUMB) / (x1 - x0 - 2.0 * THUMB).max(1.0)).clamp(0.0, 1.0);
        let n = 1 + (t * (frame.frames.max(1) - 1) as f32).round() as u32;
        session.set_export_preview_frame(n);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};

    use tooncraft_core::{ExportTab, Session};

    use super::{ExportUi, Job, Ordering, run, start};

    /// The jobs write in one folder: a test of them at a time.
    static FOLDER: Mutex<()> = Mutex::new(());

    /// Lets a job's thread do so many steps, and holds it at its look before the next.
    #[derive(Debug, Default)]
    pub(super) struct Gate {
        steps: Mutex<u32>,
        moved: Condvar,
    }

    impl Gate {
        /// The thread's look, `done` steps done: past once more are let. A minute at most: whoever
        /// waits for the thread meanwhile is what the test looks for, and fails it.
        pub(super) fn pass(&self, done: u32) {
            let steps = self.steps.lock().unwrap();
            let (_steps, waited) =
                self.moved.wait_timeout_while(steps, Duration::from_secs(60), |s| *s <= done).unwrap();
            assert!(!waited.timed_out(), "waited for while it was held");
        }

        fn let_do(&self, steps: u32) {
            *self.steps.lock().unwrap() = steps;
            self.moved.notify_all();
        }
    }

    /// One frame of the window: the page's look at the job.
    fn frame(ctx: &egui::Context, st: &mut ExportUi) {
        ctx.run_ui(egui::RawInput::default(), |ui| run(ui, st)).textures_delta.clear();
    }

    /// The job has a thread of its own: the window starts it, looks at it and calls it off without
    /// ever waiting for it, and the thread stops at its next look (the next export waiting for it).
    /// Judged by the order of things, the thread held where the test wants it, not by the clock.
    #[test]
    fn an_export_runs_off_the_windows_thread_and_cancel_closes_it_at_once() {
        let _folder = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
        let _copies = crate::copy_out::tests::alone();
        let s = Session::with_canvas(64, 64, 24);
        for f in 2..=40 {
            s.go_to_frame(f);
            s.add_drawing();
        }
        s.export_open();
        s.set_export_tab(ExportTab::ImageSequence);
        let ctx = egui::Context::default();
        let gate = Arc::new(Gate::default());
        let mut st = ExportUi { open: true, gate: Some(Arc::clone(&gate)), ..ExportUi::default() };
        let job_of = |st: &ExportUi| Arc::clone(&st.running.as_ref().expect("under way").job);
        let done = |job: &Job| job.done.load(Ordering::Acquire);
        // held before its first step: started, and the window's frames go by
        start(&s, &mut st);
        let first = job_of(&st);
        for _ in 0..10 {
            frame(&ctx, &mut st);
        }
        assert!(st.running.is_some() && done(&first) == 0, "a step was done or waited for by the window");
        // one step let: done on its thread, the window seeing how far it is
        gate.let_do(1);
        let until = Instant::now() + Duration::from_secs(60);
        while done(&first) == 0 {
            assert!(Instant::now() < until, "no step done in a minute");
            frame(&ctx, &mut st);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!((done(&first), first.steps.load(Ordering::Acquire)), (1, 40));
        assert!((first.fraction() - 1.0 / 40.0).abs() < 1e-6);
        // Cancel closes it while its thread is still held
        st.cancel(&s);
        assert!(st.running.is_none());
        assert!(st.stopping.as_ref().is_some_and(|t| !t.is_finished()), "Cancel waited for the thread");
        // a new export waits for the one called off, the window not; then it is called off too
        start(&s, &mut st);
        let second = job_of(&st);
        frame(&ctx, &mut st);
        st.cancel(&s);
        let stopping = st.stopping.take().unwrap();
        assert!(!stopping.is_finished());
        // both let go on: each stops at its next look
        gate.let_do(u32::MAX);
        stopping.join().unwrap();
        assert_eq!((done(&first), done(&second)), (1, 0));
        assert!(st.alert.is_none() && st.made.is_none());
    }

    /// What was made is copied out while the window goes on; Cancel lets go of the copy at once
    /// and asks about what was made; a copy that fails says so and can be tried again.
    #[test]
    fn a_finished_export_is_copied_off_the_windows_thread_and_kept_until_it_is_saved() {
        use crate::copy_out::tests::{alone, beside, hold_next, made, until};
        let _alone = alone();
        let (dir, from) = made("export");
        let to = dir.join("out.bin");
        let made = tooncraft_core::ExportResult {
            path: from.to_string_lossy().into_owned(),
            folder: false,
            mime: "video/mp4".into(),
            file_name: "made.bin".into(),
        };
        let ctx = egui::Context::default();
        let mut st = ExportUi { open: true, made: Some(made), ..ExportUi::default() };
        // held half-way: the window's frames go by
        let gate = hold_next();
        super::save_to(&mut st, to.clone());
        until("a block written", || {
            frame(&ctx, &mut st);
            st.copying().unwrap().fraction() > 0.0
        });
        assert!(!to.exists() && beside(&to).exists() && !st.asks());
        // Cancel, as the overlay does it
        st.copying = None;
        st.unsaved();
        assert_eq!(st.alert.as_ref().unwrap().2.len(), 2, "saved after all, or let go");
        gate.open();
        crate::copy_out::wait_for_called_off();
        assert!(!to.exists() && !beside(&to).exists(), "half made");
        // no such folder: told, with another try offered
        st.alert = None;
        super::save_to(&mut st, dir.join("gone").join("out.bin"));
        until("the failure told", || {
            frame(&ctx, &mut st);
            st.asks()
        });
        let (title, message, buttons) = st.alert.take().unwrap();
        assert!(title == "Export" && message.starts_with("The export couldn't be written: "), "{message}");
        assert!(buttons.len() == 2 && st.made.is_some());
        super::save_to(&mut st, to.clone());
        until("copied", || {
            frame(&ctx, &mut st);
            st.copying().is_none()
        });
        assert!(st.made.is_none() && !st.asks());
        assert_eq!(std::fs::read(&to).unwrap().len(), 3 << 20);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sequence's zip is made by the job: the window has only the dialog to show.
    #[test]
    fn a_sequences_zip_is_made_on_the_jobs_thread() {
        let _folder = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
        let _copies = crate::copy_out::tests::alone();
        let s = Session::with_canvas(16, 16, 24);
        s.go_to_frame(2);
        s.add_drawing();
        s.export_open();
        s.set_export_tab(ExportTab::ImageSequence);
        let made = super::export(&s, &Job::default()).unwrap();
        assert!(made.folder);
        assert!(std::fs::read(super::zip_of(&made)).unwrap().starts_with(b"PK"));
    }
}
