//! Media on the desktop's interface: Add Layer's Video, Image and Image Sequence (the system's
//! file dialogs, the Import Image alert, what went wrong) and a video row's cell. What any of it
//! means is the core's.

use std::path::Path;

use egui::{Rect, Ui, pos2, vec2};
use tooncraft_core::{ImportFor, ImportPath, ImportReport, ProgressSheet, RowAddItem, Session, chrome};

use crate::ui::{Popover, UiState, c, theme};

/// The media parts of the interface's state.
#[derive(Default)]
pub struct MediaUi {
    /// The Import Image alert is open.
    image_alert: bool,
    /// A failure to tell once: its title and message.
    message: Option<(String, String)>,
    /// A progress sheet shown though no import runs (for the snapshot scenes).
    preview: Option<ProgressSheet>,
}

impl MediaUi {
    /// The progress sheet shows as `sheet` says (for the snapshot scenes).
    pub fn show_sheet(&mut self, sheet: ProgressSheet) {
        self.preview = Some(sheet);
    }
}

/// Add Layer's Video, Image or Image Sequence picked; false for any other item (the core's).
pub fn add(session: &Session, state: &mut UiState, item: RowAddItem) -> bool {
    match item {
        RowAddItem::Video => import_video(session),
        RowAddItem::Image => state.media.image_alert = true,
        RowAddItem::ImageSequence => import_sequence(session),
        _ => return false,
    }
    true
}

/// A picked file as an import takes it: its name and where it is.
pub fn import_path(path: &Path) -> ImportPath {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    ImportPath { name, path: path.to_string_lossy().into_owned() }
}

/// What an import did, once it is over: the first file it couldn't take told, the Library closed
/// when it says so.
pub fn imported(state: &mut UiState, report: ImportReport) {
    if let Some(first) = report.failed.first() {
        state.media.message = Some(("Import Failed".to_owned(), first.clone()));
    } else if let Some(note) = report.notes.first() {
        state.media.message = Some(("Imported".to_owned(), note.clone()));
    }
    if report.close_library && state.popover == Some(Popover::Library) {
        state.popover = None;
    }
}

/// Each frame: files dropped on the window taken in as the Library's Import from Files takes the
/// files picked (one goes into the open clip as well), the progress sheet while an import runs and
/// what it did once over, the Import Image alert and any failure to tell.
pub fn frame(ui: &mut Ui, session: &Session, state: &mut UiState, screen: Rect) {
    let dropped: Vec<std::path::PathBuf> =
        ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
    if !dropped.is_empty() && !session.importing() {
        let endings = tooncraft_core::library_import_endings(false);
        let files: Vec<ImportPath> = dropped
            .iter()
            .filter(|f| {
                let ending = f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                endings.contains(&ending)
            })
            .map(|f| import_path(f))
            .collect();
        if !files.is_empty() {
            session.start_import(ImportFor::Library, files);
        }
    }
    if let Some(sheet) = session.progress_sheet().or_else(|| state.media.preview.clone()) {
        if crate::export::progress_sheet(ui, screen, &sheet.title, Some(sheet.fraction), sheet.cancellable) {
            session.cancel_import();
            state.media.preview = None;
        }
        ui.ctx().request_repaint();
    } else if let Some(report) = session.import_done() {
        imported(state, report);
    } else if session.importing() {
        ui.ctx().request_repaint();
    }
    let st = &mut state.media;
    if st.image_alert {
        let text = tooncraft_core::image_add_text();
        let buttons: Vec<(&str, bool)> = text.iter().skip(1).map(|t| (t.as_str(), false)).collect();
        if let Some(i) = crate::projects::top_alert(ui, screen, text.first().map_or("", String::as_str), "", &buttons) {
            st.image_alert = false;
            // the desktop has no photo library: both take a picture file
            if i < 2 {
                import_image(session);
            }
        }
    }
    if let Some((title, message)) = st.message.clone()
        && crate::projects::top_alert(ui, screen, &title, &message, &[("OK", false)]).is_some()
    {
        st.message = None;
    }
}

fn picture_endings() -> Vec<String> {
    tooncraft_core::picture_import_endings()
}

/// Add Layer › Video: the movie picked taken in under the progress sheet.
fn import_video(session: &Session) {
    let endings = tooncraft_core::video_import_endings();
    let Some(path) = rfd::FileDialog::new().add_filter("Movies", &endings).pick_file() else { return };
    session.start_import(ImportFor::Video, vec![import_path(&path)]);
}

/// Add Layer › Image: the picture picked taken in under the progress sheet.
fn import_image(session: &Session) {
    let endings = tooncraft_core::image_import_endings();
    let Some(path) = rfd::FileDialog::new().add_filter("Pictures", &endings).pick_file() else { return };
    take_image(session, &path);
}

fn take_image(session: &Session, path: &Path) {
    session.start_import(ImportFor::Image, vec![import_path(path)]);
}

/// Add Layer › Image Sequence: the pictures picked taken in under the progress sheet.
fn import_sequence(session: &Session) {
    let Some(paths) = rfd::FileDialog::new().add_filter("Pictures", &picture_endings()).pick_files() else { return };
    session.start_import(ImportFor::ImageSequence, paths.iter().map(|p| import_path(p)).collect());
}

/// A video row's one cell from `x0` to `x1` at the row whose top is `y`: a strip of the cell's
/// ground with a film's perforations along its edges, every 10 points.
pub fn video_cell(p: &egui::Painter, x0: f32, x1: f32, y: f32) {
    let h = chrome::TIMELINE_ROW;
    let span = Rect::from_min_max(pos2(x0 + 1.0, y + 1.0), pos2(x1 - 1.0, y + h - 1.0));
    p.rect_filled(span, chrome::CELL_RADIUS, c(theme().camera_cell));
    let hole = c(theme().camera_glyph).gamma_multiply(0.4);
    let mut x = span.left() + 3.0;
    while x + 4.0 < span.right() {
        for top in [span.top() + 3.0, span.bottom() - 7.0] {
            p.rect_filled(Rect::from_min_size(pos2(x, top), vec2(4.0, 4.0)), 1.0, hole);
        }
        x += 10.0;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::time::{Duration, Instant};

    use tooncraft_core::Session;

    use super::{imported, take_image};
    use crate::ui::UiState;

    /// Import Image leaves the file to the import's thread (the window goes on under the progress
    /// sheet), and one that can't be read is told.
    #[test]
    fn a_picture_picked_is_read_aside_and_one_that_cant_be_read_is_told() {
        let s = Session::with_canvas(64, 64, 24);
        let mut state = UiState::default();
        take_image(&s, &std::env::temp_dir().join("tooncraft-no-such-picture.png"));
        assert!(s.importing(), "read on the window's thread");
        let until = Instant::now() + Duration::from_secs(60);
        let report = loop {
            if let Some(r) = s.import_done() {
                break r;
            }
            assert!(Instant::now() < until, "the import didn't end");
            std::thread::sleep(Duration::from_millis(2));
        };
        imported(&mut state, report);
        let (title, message) = state.media.message.unwrap();
        assert_eq!(title, "Import Failed");
        assert!(message.starts_with("tooncraft-no-such-picture.png: "), "{message}");
    }
}
