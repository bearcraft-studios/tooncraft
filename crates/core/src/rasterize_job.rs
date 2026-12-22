//! The row menu's Rasterize and Merge Down away from the interface's thread: a long row's frames, each
//! drawn whole, take many seconds, and an interface waiting for them looks hung (Android offers to close
//! such an app). They are drawn on a thread of their own under the progress sheet imports show
//! (its Cancel leaves everything as it was), nothing else changing the project meanwhile; then
//! they go in as one undo step. A few frames are waited for, so that no sheet flashes by.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};

use tooncraft_engine::project::DrawingLayer;

use crate::editor::{DrawnFrame, Editor, MergeWork, RowsWork};
use crate::{ProgressSheet, Session, State};

/// How long the interface waits for the frames before the sheet shows instead.
const QUICK: Duration = Duration::from_millis(100);

/// What is done to the rows.
#[derive(Debug)]
enum Work {
    Rasterize(RowsWork),
    Merge(MergeWork),
}

/// What of it is drawn.
#[derive(Debug)]
enum Made {
    Frames(Vec<DrawnFrame>),
    Layers(Vec<DrawingLayer>),
}

impl Work {
    /// The sheet's title.
    fn title(&self) -> &'static str {
        match self {
            Work::Rasterize(_) => "Rasterizing",
            Work::Merge(_) => "Merging",
        }
    }

    /// How many pictures it draws.
    fn pictures(&self) -> usize {
        match self {
            Work::Rasterize(w) => w.frames() as usize,
            Work::Merge(w) => w.drawn(),
        }
    }

    fn draw(&self, go_on: impl FnMut(f32) -> bool) -> Option<Made> {
        match self {
            Work::Rasterize(w) => w.draw(go_on).map(Made::Frames),
            Work::Merge(w) => w.draw(go_on).map(Made::Layers),
        }
    }

    /// `made` of it put in, as one undo step; whether it was.
    fn land(&self, editor: &mut Editor, made: Made) -> bool {
        match (self, made) {
            (Work::Rasterize(w), Made::Frames(frames)) => editor.land_rasterized(w, frames),
            (Work::Merge(w), Made::Layers(layers)) => editor.land_merged(w, layers),
            _ => false,
        }
    }

    #[cfg(test)]
    fn width(&self) -> u32 {
        match self {
            Work::Rasterize(w) => w.width(),
            Work::Merge(w) => w.width(),
        }
    }
}

/// Rows being rasterized or merged.
#[derive(Debug)]
pub(crate) struct Job {
    work: Work,
    cancelled: AtomicBool,
    progress: Mutex<f32>,
    over: Mutex<Option<Drawn>>,
    told: Condvar,
    started: Instant,
}

/// What its thread ended with.
#[derive(Debug)]
enum Drawn {
    All(Made),
    Cancelled,
    Failed,
}

impl Job {
    fn new(work: Work) -> Job {
        Job {
            work,
            cancelled: AtomicBool::new(false),
            progress: Mutex::new(0.0),
            over: Mutex::new(None),
            told: Condvar::new(),
            started: Instant::now(),
        }
    }

    /// Draws every picture. However it ends, it says so: the editor is held until then.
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
            Ok(Some(made)) => Drawn::All(made),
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

/// The rows being rasterized or merged in `st`, if any, called off and let go of: their project is left.
pub(crate) fn call_off(st: &mut State) {
    if let Some(job) = st.rasterize.take() {
        job.cancelled.store(true, Ordering::SeqCst);
        st.editor.set_rasterizing(false);
        let what = job.work.title();
        crate::applog::work::told("rows", false, &format!("{what} rows was called off: their project was left"));
    }
}

impl Session {
    /// Rasterize on row `index`: whether it was done, or goes on under the progress sheet (put in
    /// by [`Session::import_done`] once drawn).
    pub(crate) fn rasterize_rows(&self, index: usize) -> bool {
        self.work_on_rows(|e| e.rows_to_rasterize(index).map(Work::Rasterize))
    }

    /// Merge Down on row `index`, as [`Session::rasterize_rows`].
    pub(crate) fn merge_rows(&self, index: usize) -> bool {
        self.work_on_rows(|e| e.rows_to_merge(index).map(Work::Merge))
    }

    /// The work `asked` of the editor (none: nothing to do) drawn away from it.
    fn work_on_rows(&self, asked: impl FnOnce(&mut Editor) -> Option<Work>) -> bool {
        let job = self.with(|st| {
            if st.import.is_some() || st.rasterize.is_some() {
                return None;
            }
            let job = Arc::new(Job::new(asked(&mut st.editor)?));
            st.editor.set_rasterizing(true);
            st.rasterize = Some(Arc::clone(&job));
            Some(job)
        });
        let Some(job) = job else { return false };
        let (worker, shared) = (Arc::clone(&job), Arc::downgrade(&self.shared));
        let spawned = std::thread::Builder::new().name("rows".into()).spawn(move || {
            worker.run();
            if let Some(s) = shared.upgrade() {
                s.wake.notify_all();
            }
        });
        if let Err(e) = spawned {
            log::error!("no thread to draw rows on: {e}");
            job.end(Drawn::Failed);
        }
        job.wait(QUICK);
        self.rasterize_over().unwrap_or(true)
    }

    /// The progress sheet while rows are rasterized or merged.
    pub(crate) fn rasterize_sheet(&self) -> Option<ProgressSheet> {
        let job = self.with(|st| st.rasterize.clone())?;
        if job.over.lock().is_some() {
            return None;
        }
        Some(ProgressSheet { title: job.work.title().to_owned(), fraction: *job.progress.lock(), cancellable: true })
    }

    /// The sheet's Cancel: the rows stay as they are.
    pub(crate) fn cancel_rasterize(&self) {
        if let Some(job) = self.with(|st| st.rasterize.clone()) {
            job.cancelled.store(true, Ordering::SeqCst);
        }
    }

    /// Once everything is drawn: put in, as one undo step; whether they were (none while they are
    /// still drawn, or none are).
    pub(crate) fn rasterize_over(&self) -> Option<bool> {
        self.with(|st| {
            let job = Arc::clone(st.rasterize.as_ref()?);
            let over = job.over.lock().take()?;
            st.rasterize = None;
            st.editor.set_rasterizing(false);
            let (landed, how) = match over {
                // (Cancel tapped as the last picture was drawn)
                Drawn::All(_) if job.cancelled.load(Ordering::SeqCst) => (false, "cancelled"),
                Drawn::All(made) => match job.work.land(&mut st.editor, made) {
                    true => (true, "done"),
                    false => (false, "dropped: another clip was open, or its rows had changed"),
                },
                Drawn::Cancelled => (false, "cancelled"),
                Drawn::Failed => (false, "failed"),
            };
            crate::applog::work::told(
                "rows",
                false,
                &format!(
                    "{} rows, {} pictures, {how} after {} ms",
                    job.work.title(),
                    job.work.pictures(),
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

    use crate::{Phase, PointerEvent, PointerKind, RowAction, Session, Shortcut};

    /// A project of this width draws slowly: 20 ms more a frame, as a big canvas does.
    const SLOW_WIDTH: u32 = 203;

    pub(super) fn slowly(work: &super::Work) {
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
                assert!(sheet.cancellable && sheet.fraction >= furthest);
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

    /// As [`session`], a second row under the first, a blue square moving through as many frames,
    /// the first at half opacity: merged, they are a picture a frame.
    fn two_rows(frames: u32) -> std::sync::Arc<Session> {
        use tooncraft_engine::easing::Easing;
        use tooncraft_engine::geom::Vec2;
        use tooncraft_engine::keyframes::{KeyValue, POINT, POSITION};
        let s = session(SLOW_WIDTH, frames);
        s.with(|st| {
            let e = &mut st.editor;
            let mut under = e.project.new_animation_layer("Under");
            let mut d = e.project.new_drawing(1, frames);
            d.layers[0].pixels.paste(80, 40, 20, 20, &[0, 0, 255, 255].repeat(400));
            let keys = d.layers[0].keyframes.channel_mut(POSITION, POINT).unwrap();
            for (f, x) in [(0, 0.0), (i64::from(frames) - 1, 20.0)] {
                let at = KeyValue::Point { at: Vec2::new(x, 0.0), inward: Vec2::ZERO, outward: Vec2::ZERO };
                keys.set(f, at, &Easing::default());
            }
            under.drawings = vec![d];
            let rows = &mut e.project.scenes[0].layers;
            rows[0].opacity = 0.5;
            rows.insert(1, under);
        });
        s
    }

    #[test]
    fn long_rows_are_merged_under_the_sheet_as_one_step_nothing_else_changing_them_meanwhile() {
        let s = two_rows(60);
        let project = |s: &Session| s.with(|st| st.editor.project.clone());
        let (before, was) = (project(&s), steps(&s));
        assert!(s.row_action(0, RowAction::MergeDown));
        // the interface goes on before they are drawn
        assert!(s.importing() && rows(&s).len() == 2);
        assert_eq!(s.progress_sheet().map(|p| (p.title, p.cancellable)), Some(("Merging".to_owned(), true)));
        assert!(!s.row_action(0, RowAction::Delete) && !s.row_action(0, RowAction::MergeDown) && !s.undo());
        assert!(!s.row_action(0, RowAction::Rasterize));
        assert!(s.importing(), "too quick to tell");
        assert!(project(&s) == before && steps(&s) == was);
        until_over(&s);
        assert_eq!(rows(&s), [("Layer 1".to_owned(), true, 60)]);
        let pixels = s.edit(|e| {
            let l = &e.clip().unwrap().layers[0].drawings[59].layers[0];
            (l.pixels.pixel(30, 50), l.pixels.pixel(82, 50), l.pixels.pixel(110, 50))
        });
        assert_eq!(pixels, ([128, 0, 0, 128], [0; 4], [0, 0, 255, 255]));
        assert_eq!(steps(&s), was + 1);
        assert!(s.undo());
        assert!(project(&s) == before);
    }

    #[test]
    fn rows_of_shapes_are_merged_away_from_the_interface_too() {
        use tooncraft_engine::brush::{LineCap, LineJoin};
        use tooncraft_engine::colour::Rgba;
        use tooncraft_engine::geom::Vec2;
        use tooncraft_engine::vector::{VectorArt, VectorShape};
        let s = session(SLOW_WIDTH, 1);
        s.with(|st| {
            let p = &mut st.editor.project;
            let made: Vec<_> = [20.0_f32, 100.0]
                .iter()
                .map(|&x| {
                    let mut row = p.new_animation_layer("Lines");
                    row.drawings = (1..=60)
                        .map(|f| {
                            let mut d = p.new_drawing(f, 1);
                            let mut l = p.new_vector_layer("Line");
                            let line = [Vec2::new(x, 50.0), Vec2::new(x + 20.0, 50.0)];
                            let shape = VectorShape::stroked(&line, Rgba::BLACK, 4.0, LineCap::Butt, LineJoin::Miter);
                            l.vector = Some(VectorArt { shapes: vec![shape].into() });
                            l.redraw();
                            d.layers = vec![l];
                            d
                        })
                        .collect();
                    row
                })
                .collect();
            p.scenes[0].layers = made;
        });
        assert!(s.row_action(0, RowAction::MergeDown));
        assert!(s.importing() && rows(&s).len() == 2);
        until_over(&s);
        assert_eq!(rows(&s), [("Lines".to_owned(), true, 60)]);
        let (ids, held) = s.edit(|e| {
            let layers: Vec<_> = e.clip().unwrap().layers[0].drawings.iter().map(|d| d.layers[0].clone()).collect();
            let l = &layers[59];
            let held = (l.vector.as_ref().unwrap().shapes.len(), l.pixels.pixel(30, 50)[3], l.pixels.pixel(110, 50)[3]);
            (layers.iter().map(|l| l.id).collect::<std::collections::HashSet<_>>().len(), held)
        });
        assert_eq!((ids, held), (60, (2, 255, 255)));
    }

    #[test]
    fn a_merge_cancelled_or_whose_project_is_left_changes_nothing() {
        let s = two_rows(200);
        let before = (rows(&s), steps(&s));
        assert!(s.row_action(0, RowAction::MergeDown));
        s.cancel_import();
        until_over(&s);
        assert_eq!((rows(&s), steps(&s)), before);
        assert!(s.row_action(0, RowAction::MergeDown));
        assert!(s.importing());
        s.close_project().unwrap();
        assert!(!s.importing() && s.progress_sheet().is_none() && s.import_done().is_none());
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
