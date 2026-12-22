//! The row menu's Rasterize away from the interface's thread: a long row's frames, each drawn
//! whole, take many seconds, and an interface waiting for them looks hung (Android offers to close
//! such an app). They are drawn on a thread of their own under the progress sheet imports show
//! (its Cancel leaves everything as it was), nothing else changing the project meanwhile; then
//! they go in as one undo step. A few frames are waited for, so that no sheet flashes by.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};

use crate::editor::{DrawnFrame, RowsWork};
use crate::{ProgressSheet, Session, State};

/// How long the interface waits for the frames before the sheet shows instead.
const QUICK: Duration = Duration::from_millis(100);

/// The sheet's title.
const TITLE: &str = "Rasterizing";

/// Rows being rasterized.
#[derive(Debug)]
pub(crate) struct Job {
    work: RowsWork,
    cancelled: AtomicBool,
    progress: Mutex<f32>,
    over: Mutex<Option<Drawn>>,
    told: Condvar,
    started: Instant,
}

/// What its thread ended with.
#[derive(Debug)]
enum Drawn {
    Frames(Vec<DrawnFrame>),
    Cancelled,
    Failed,
}

impl Job {
    fn new(work: RowsWork) -> Job {
        Job {
            work,
            cancelled: AtomicBool::new(false),
            progress: Mutex::new(0.0),
            over: Mutex::new(None),
            told: Condvar::new(),
            started: Instant::now(),
        }
    }

    /// Draws every frame. However it ends, it says so: the editor is held until then.
    fn run(&self) {
        let drawn = catch_unwind(AssertUnwindSafe(|| {
            self.work.draw(|done| {
                *self.progress.lock() = done;
                #[cfg(test)]
                tests::slowly(&self.work);
                !self.cancelled.load(Ordering::SeqCst)
            })
        }));
        self.end(match drawn {
            Ok(Some(frames)) => Drawn::Frames(frames),
            Ok(None) => Drawn::Cancelled,
            Err(_) => Drawn::Failed,
        });
    }

    fn end(&self, how: Drawn) {
        *self.over.lock() = Some(how);
        self.told.notify_all();
    }

    /// Waits until it is over, `longest` at most.
    fn wait(&self, longest: Duration) {
        let mut over = self.over.lock();
        if over.is_none() {
            self.told.wait_for(&mut over, longest);
        }
    }
}

/// The rows being rasterized in `st`, if any, called off and let go of: their project is left.
pub(crate) fn call_off(st: &mut State) {
    if let Some(job) = st.rasterize.take() {
        job.cancelled.store(true, Ordering::SeqCst);
        st.editor.set_rasterizing(false);
        crate::applog::work::told("rasterize", false, "rows being rasterized were called off: their project was left");
    }
}

impl Session {
    /// Rasterize on row `index`: whether it was done, or goes on under the progress sheet (put in
    /// by [`Session::import_done`] once drawn).
    pub(crate) fn rasterize_rows(&self, index: usize) -> bool {
        let job = self.with(|st| {
            if st.import.is_some() || st.rasterize.is_some() {
                return None;
            }
            let job = Arc::new(Job::new(st.editor.rows_to_rasterize(index)?));
            st.editor.set_rasterizing(true);
            st.rasterize = Some(Arc::clone(&job));
            Some(job)
        });
        let Some(job) = job else { return false };
        let (worker, shared) = (Arc::clone(&job), Arc::downgrade(&self.shared));
        let spawned = std::thread::Builder::new().name("rasterize".into()).spawn(move || {
            worker.run();
            if let Some(s) = shared.upgrade() {
                s.wake.notify_all();
            }
        });
        if let Err(e) = spawned {
            log::error!("no thread to rasterize on: {e}");
            job.end(Drawn::Failed);
        }
        job.wait(QUICK);
        self.rasterize_over().unwrap_or(true)
    }

    /// The progress sheet while rows are rasterized.
    pub(crate) fn rasterize_sheet(&self) -> Option<ProgressSheet> {
        let job = self.with(|st| st.rasterize.clone())?;
        if job.over.lock().is_some() {
            return None;
        }
        Some(ProgressSheet { title: TITLE.to_owned(), fraction: *job.progress.lock(), cancellable: true })
    }

    /// The sheet's Cancel: the rows stay as they are.
    pub(crate) fn cancel_rasterize(&self) {
        if let Some(job) = self.with(|st| st.rasterize.clone()) {
            job.cancelled.store(true, Ordering::SeqCst);
        }
    }

    /// Once the frames are drawn: put in, as one undo step; whether they were (none while they are
    /// still drawn, or none are).
    pub(crate) fn rasterize_over(&self) -> Option<bool> {
        self.with(|st| {
            let job = Arc::clone(st.rasterize.as_ref()?);
            let over = job.over.lock().take()?;
            st.rasterize = None;
            st.editor.set_rasterizing(false);
            let (landed, how) = match over {
                // (Cancel tapped as the last frame was drawn)
                Drawn::Frames(_) if job.cancelled.load(Ordering::SeqCst) => (false, "cancelled"),
                Drawn::Frames(frames) => match st.editor.land_rasterized(&job.work, frames) {
                    true => (true, "done"),
                    false => (false, "dropped: another clip was open, or its rows had changed"),
                },
                Drawn::Cancelled => (false, "cancelled"),
                Drawn::Failed => (false, "failed"),
            };
            crate::applog::work::told(
                "rasterize",
                false,
                &format!(
                    "rows rasterized, {} frames, {how} after {} ms",
                    job.work.frames(),
                    job.started.elapsed().as_millis()
                ),
            );
            Some(landed)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use tooncraft_engine::project::Project;

    use crate::editor::RowsWork;
    use crate::{Phase, PointerEvent, PointerKind, RowAction, Session, Shortcut};

    /// A project of this width draws slowly: 20 ms more a frame, as a big canvas does.
    const SLOW_WIDTH: u32 = 203;

    pub(super) fn slowly(work: &RowsWork) {
        if work.width() == SLOW_WIDTH {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A session on a row whose one drawing, a red square, lasts `frames` frames.
    fn session(width: u32, frames: u32) -> std::sync::Arc<Session> {
        let s = Session::with_canvas(width, 100, 24);
        let mut p = Project::new("Long", width, 100, 24);
        let d = &mut p.scenes[0].layers[0].drawings[0];
        d.length = frames;
        d.layers[0].pixels.paste(20, 40, 20, 20, &[255, 0, 0, 255].repeat(400));
        s.with(|st| st.editor.open(p, &tooncraft_engine::projfile::EditState::default()));
        s
    }

    /// The rows: each with its name, whether it shows and how many drawings it has.
    fn rows(s: &Session) -> Vec<(String, bool, usize)> {
        s.edit(|e| e.clip().unwrap().layers.iter().map(|r| (r.name.clone(), r.visible, r.drawings.len())).collect())
    }

    fn steps(s: &Session) -> usize {
        s.edit(|e| e.undo_steps())
    }

    /// Frames of the interface until the work is over: how many showed the sheet, how far it went.
    fn until_over(s: &Session) -> (usize, f32) {
        let (mut sheets, mut furthest) = (0, 0.0_f32);
        let until = Instant::now() + Duration::from_secs(60);
        while s.importing() {
            assert!(Instant::now() < until, "it never ends");
            if let Some(sheet) = s.progress_sheet() {
                assert!(sheet.cancellable && sheet.title == super::TITLE && sheet.fraction >= furthest);
                (sheets, furthest) = (sheets + 1, sheet.fraction);
            } else if let Some(report) = s.import_done() {
                assert!(report.failed.is_empty() && report.notes.is_empty() && !report.close_library);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        (sheets, furthest)
    }

    #[test]
    fn a_long_row_is_rasterized_under_the_sheet_never_holding_the_interface_up() {
        let s = session(SLOW_WIDTH, 60);
        let before = steps(&s);
        // sixty frames of 20 ms and more: 1.2 s in one go on the interface's thread
        let asked = Instant::now();
        assert!(s.row_action(0, RowAction::Rasterize));
        assert!(asked.elapsed() < Duration::from_millis(700), "held up {:?}", asked.elapsed());
        assert!(s.importing() && rows(&s).len() == 1);
        let (sheets, furthest) = until_over(&s);
        assert!(sheets > 3 && furthest > 0.5, "{sheets} sheets, as far as {furthest}");
        assert_eq!(rows(&s), [("Layer 2".to_owned(), true, 60), ("Layer 1".to_owned(), false, 1)]);
        let (pixel, pivot) = s.edit(|e| {
            let l = &e.clip().unwrap().layers[0].drawings[59].layers[0];
            (l.pixels.pixel(30, 50), l.transform.pivot)
        });
        assert_eq!(pixel, [255, 0, 0, 255]);
        assert_eq!(pivot.map(|p| (p.x, p.y)), Some((30.0, 50.0)));
        // one step, taken back whole
        assert_eq!(steps(&s), before + 1);
        assert!(s.undo());
        assert_eq!(rows(&s), [("Layer 1".to_owned(), true, 1)]);
    }

    #[test]
    fn cancel_leaves_the_rows_as_they_were() {
        let s = session(SLOW_WIDTH, 200);
        let before = (rows(&s), steps(&s));
        assert!(s.row_action(0, RowAction::Rasterize));
        s.cancel_import();
        let asked = Instant::now();
        until_over(&s);
        assert!(asked.elapsed() < Duration::from_secs(2), "it went on: {:?}", asked.elapsed());
        assert_eq!((rows(&s), steps(&s)), before);
        // and the editor works again
        assert!(s.row_action(0, RowAction::Duplicate));
        assert_eq!(rows(&s).len(), 2);
    }

    #[test]
    fn nothing_else_changes_the_rows_while_they_are_rasterized() {
        let s = session(SLOW_WIDTH, 60);
        assert!(s.row_action(0, RowAction::Duplicate));
        let project = |s: &Session| s.with(|st| st.editor.project.clone());
        let (before, was) = (project(&s), steps(&s));
        assert!(s.row_action(0, RowAction::Rasterize));
        // the menus, a second Rasterize, undo and redo, keys and the pen
        assert!(!s.row_action(0, RowAction::Delete) && !s.row_action(1, RowAction::Rasterize));
        assert!(!s.undo() && !s.redo());
        s.edit(|e| crate::keys::run(e, Shortcut::AddDrawing, 0.0));
        s.edit(|e| crate::keys::run(e, Shortcut::Undo, 0.0));
        for (phase, x) in [(Phase::Down, 20.0), (Phase::Move, 90.0), (Phase::Up, 90.0)] {
            s.pointer(PointerEvent {
                id: 1,
                phase,
                kind: PointerKind::Pen,
                x,
                y: 20.0,
                pressure: 0.5,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time: 0.0,
            });
        }
        assert!(s.importing(), "too quick to tell");
        assert!(project(&s) == before && steps(&s) == was);
        until_over(&s);
        assert_eq!(rows(&s).len(), 3);
        assert_eq!(steps(&s), was + 1);
        assert!(s.undo());
        assert!(project(&s) == before);
    }

    #[test]
    fn a_project_left_meanwhile_gets_nothing_put_in() {
        let s = session(SLOW_WIDTH, 200);
        assert!(s.row_action(0, RowAction::Rasterize));
        s.close_project().unwrap();
        assert!(!s.importing() && s.progress_sheet().is_none() && s.import_done().is_none());
        assert_eq!(rows(&s).len(), 1);
        assert!(s.row_action(0, RowAction::Duplicate));
    }

    #[test]
    fn a_short_row_is_done_at_once_without_a_sheet() {
        crate::timed_tries::in_three_tries(|| {
            let s = session(200, 2);
            assert!(s.row_action(0, RowAction::Rasterize));
            assert!(!s.importing());
            assert_eq!(rows(&s).len(), 2);
        });
    }
}
