//! What is left to do with a project's file once the project is left: the thumbnails its last saves
//! put off are drawn, and the changes kept beside it (see [`crate::changes`]) are put into it, so
//! that it is one whole file again. The projects screen shows meanwhile, on a thread of its own: the
//! project is on the disk whole before any of this starts, and each step is written beside and moved
//! into place, so an app ended in the middle loses nothing (what was left is done after the next
//! time the project is left). The project stays held for this window until it is over, and whatever
//! wants it before then (it is opened again, renamed, moved, deleted) has the work called off first:
//! see [`let_go`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};
use tooncraft_engine::project::Project;
use tooncraft_engine::projfile::{self, EditState};

use crate::changes::{self, LastSave};
use crate::held::{Hold, known_by};

/// How long thumbnails are drawn between two saves of them.
const ROUND: Duration = Duration::from_secs(10);

/// The work on one project.
#[derive(Debug, Default)]
struct Job {
    /// Called off.
    off: AtomicBool,
    /// No more thumbnails are drawn: another project opens, and wants the memory this one takes.
    no_drawing: AtomicBool,
    over: Mutex<bool>,
    ended: Condvar,
}

/// The work under way, by what the projects' files are known by.
static UNDER_WAY: Mutex<BTreeMap<PathBuf, Arc<Job>>> = Mutex::new(BTreeMap::new());

/// What is left to do with a project's file.
#[derive(Debug)]
pub(crate) struct Left {
    /// The project's file, as the last save left it.
    pub(crate) last: LastSave,
    /// The project as it was saved, while thumbnails of it are owed.
    pub(crate) project: Option<(Project, EditState)>,
}

impl Left {
    /// Whether there is anything to do: where the editor was, kept beside the file, may stay there.
    pub(crate) fn any(&self) -> bool {
        self.last.owed > 0 || (self.last.changes && !self.last.place)
    }

    fn run(self, job: &Job) {
        let started = Instant::now();
        let Left { mut last, project } = self;
        let on = || !job.off.load(Ordering::Acquire);
        let mut drawn = 0;
        if let Some((project, state)) = project {
            while last.owed > 0 && on() && !job.no_drawing.load(Ordering::Acquire) {
                let until = Instant::now() + ROUND;
                let draw = |_: f32| on() && !job.no_drawing.load(Ordering::Acquire) && Instant::now() < until;
                let made = projfile::prepare(&project, &state, last.at, &last.packs, &draw);
                let (file, packs) = match made {
                    Ok(made) => made,
                    Err(e) => {
                        log::warn!("the thumbnails left to draw weren't: {e}");
                        break;
                    }
                };
                last.packs = packs;
                if file.owed() >= last.owed || !on() {
                    break;
                }
                // (nothing of the project changes by it)
                if let Err(e) = last.put(&file, true, true, &|_| on()) {
                    tell("the thumbnails drawn after it was left weren't kept", &last.path, &e);
                    break;
                }
                drawn += last.owed - file.owed();
                last.owed = file.owed();
            }
        }
        let path = std::mem::take(&mut last.path);
        let fold = last.changes && !last.place && on();
        // (what the project and its packed pictures take is let go of before the long part)
        drop(last);
        let folded = fold
            && match changes::fold(&path, &on) {
                Ok(()) => true,
                Err(e) => {
                    tell("its changes stay beside its file", &path, &e);
                    false
                }
            };
        crate::applog::work::told(
            "save",
            false,
            &format!(
                "the project left was finished in {} ms: {drawn} thumbnails drawn, {}",
                started.elapsed().as_millis(),
                if folded {
                    "its changes put into its file"
                } else if on() {
                    "its file as it was"
                } else {
                    "called off"
                }
            ),
        );
    }
}

/// `what` came of the project file at `path` for `e` (one called off is nothing to tell).
fn tell(what: &str, path: &Path, e: &std::io::Error) {
    if e.kind() != std::io::ErrorKind::Interrupted {
        log::warn!("{what}: {}", crate::applog::work::hidden(&e.to_string(), &path.to_string_lossy()));
    }
}

/// Marks its job over as it goes, whatever ended it, the project let go of just before.
struct Ends {
    key: PathBuf,
    job: Arc<Job>,
    hold: Option<Hold>,
}

impl Drop for Ends {
    fn drop(&mut self) {
        let mut jobs = UNDER_WAY.lock();
        if jobs.get(&self.key).is_some_and(|j| Arc::ptr_eq(j, &self.job)) {
            jobs.remove(&self.key);
        }
        drop(jobs);
        self.hold = None;
        *self.job.over.lock() = true;
        self.job.ended.notify_all();
    }
}

/// Does what is `left` to do with a project's file on a thread of its own, the project held by
/// `hold` until it is over.
pub(crate) fn start(left: Left, hold: Option<Hold>) {
    if !left.any() {
        return;
    }
    let key = known_by(&left.last.path);
    let_go(&left.last.path);
    let job = Arc::new(Job::default());
    UNDER_WAY.lock().insert(key.clone(), Arc::clone(&job));
    let ends = Ends { key, job, hold };
    let started = std::thread::Builder::new().name("finishing".into()).spawn(move || {
        let ends = ends;
        left.run(&ends.job);
    });
    // (then all stays as it was saved)
    if let Err(e) = started {
        log::warn!("no thread to finish the project left on: {e}");
    }
}

impl Job {
    /// Waits until it is over, `until` at most (none: however long it takes). Whether it is.
    fn wait(&self, until: Option<Instant>) -> bool {
        let mut over = self.over.lock();
        while !*over {
            match until {
                None => self.ended.wait(&mut over),
                Some(until) => {
                    if self.ended.wait_until(&mut over, until).timed_out() {
                        return *over;
                    }
                }
            }
        }
        true
    }
}

/// The work under way on the project at `path` (or on any in the folder there) called off, and
/// waited for: a block of a file, or one thumbnail, at most.
pub(crate) fn let_go(path: &Path) {
    if UNDER_WAY.lock().is_empty() {
        return;
    }
    let key = known_by(path);
    let jobs: Vec<Arc<Job>> =
        UNDER_WAY.lock().iter().filter(|(k, _)| k.starts_with(&key)).map(|(_, j)| Arc::clone(j)).collect();
    for job in &jobs {
        job.off.store(true, Ordering::Release);
    }
    for job in jobs {
        job.wait(None);
    }
}

/// Another project opens: no more thumbnails are drawn of those left, so that the memory they take is
/// let go of.
pub(crate) fn draw_no_more() {
    for job in UNDER_WAY.lock().values() {
        job.no_drawing.store(true, Ordering::Release);
    }
}

/// How long the app's end waits for the files of projects left (see [`app_ends`]).
pub const LONGEST: Duration = Duration::from_secs(5);

/// The app ends, its window gone: no more thumbnails are drawn, and the files of the projects left are
/// written whole when that is done in a moment ([`LONGEST`]).
pub fn app_ends() {
    draw_no_more();
    finish(LONGEST);
}

/// What is left to do with the project files waited for, `longest` at most, and called off then (all
/// is saved already: their changes stay beside the files). Whether it was done.
pub(crate) fn finish(longest: Duration) -> bool {
    let until = Instant::now() + longest;
    let jobs: Vec<Arc<Job>> = UNDER_WAY.lock().values().cloned().collect();
    let mut done = true;
    for job in jobs {
        if !job.wait(Some(until)) {
            job.off.store(true, Ordering::Release);
            job.wait(Some(Instant::now() + Duration::from_secs(5)));
            done = false;
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::tests::{Folder, noise, opened, pixels};

    /// Thumbnails cost a phone up to a second each: leaving draws them for a moment only, the rest
    /// are drawn once the project is left.
    #[test]
    fn thumbnails_put_off_are_drawn_after_the_project_is_left() {
        let dir = Folder::new("owed");
        let path = dir.project("Rigs");
        let s = opened(&path);
        // the second and third scenes painted (the first stands for the project: always drawn)
        s.with(|st| {
            for (n, c) in st.editor.project.scenes.iter_mut().enumerate().skip(1) {
                c.layers[0].drawings[0].layers[0].pixels.paste(20, 20, 160, 160, &noise(100 + n as u32));
            }
        });
        s.save_drawing_for(Duration::ZERO).unwrap().unwrap();
        let owed = |s: &crate::Session| s.shared.saving.lock().as_ref().map(|l| l.owed);
        assert_eq!(owed(&s), Some(2));
        let work = pixels(&s);
        let (left, hold) = s.let_go_saved();
        let left = left.unwrap();
        assert!(left.any() && left.project.is_some());
        // another project opened meanwhile: none drawn, the file put together all the same
        let job = Job::default();
        job.no_drawing.store(true, Ordering::Release);
        left.run(&job);
        drop(hold);
        // (the changes put into it stay beside it until it is read)
        use tooncraft_engine::projfile::changes::{Standing, standing};
        assert_eq!(standing(&path), Standing::Taken);
        let s = opened(&path);
        assert!(pixels(&s) == work);
        s.go_to_frame(3);
        s.save_drawing_for(Duration::ZERO).unwrap().unwrap();
        assert_eq!(owed(&s), Some(2));
        // with nothing else to do: all of them
        let (left, _hold) = s.let_go_saved();
        left.unwrap().run(&Job::default());
        let s = opened(&path);
        assert!(pixels(&s) == work);
        s.go_to_frame(4);
        s.save_drawing_for(Duration::ZERO).unwrap().unwrap();
        assert_eq!(owed(&s), Some(0));
    }
}
