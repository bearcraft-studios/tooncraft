//! What is left to do with a project's file once the project is left: the thumbnails its last saves
//! put off are drawn, and the changes kept beside it (see [`crate::changes`]) are put into it, so
//! that it is one whole file again. The projects screen shows meanwhile, on a thread of its own: the
//! project is on the disk whole before any of this starts, and each step is written beside and moved
//! into place, so an app ended in the middle loses nothing (what was left is done after the next
//! time the project is left). The project stays held for this window until it is over, and whatever
//! wants it before then (it is opened again, renamed, moved, deleted) has the work called off first:
//! see [`let_go`]. Another window that wants it asks for it: see [`Lent`].
//!
//! A project whose changes an ended app left beside its file is made one whole file again too, once
//! the projects screen has shown for a while ([`leftovers`]): an older version of the app, or a copy
//! of the file made by hand, knows nothing of what lies beside it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use parking_lot::{Condvar, Mutex};
use tooncraft_engine::project::Project;
use tooncraft_engine::projfile::{self, EditState};

use crate::changes::{self, LastSave};
use crate::held::{Hold, Lent, known_by};

/// How long thumbnails are drawn between two saves of them.
const ROUND: Duration = Duration::from_secs(10);

/// The work on one project.
#[derive(Debug, Default)]
struct Job {
    /// Called off.
    off: AtomicBool,
    /// No more thumbnails are drawn: another project opens, and wants the memory this one takes.
    no_drawing: AtomicBool,
    /// What an ended app left is finished: any project that opens calls it off.
    leftover: bool,
    /// The project, lent to this work until another window asks for it.
    lent: Mutex<Option<Lent>>,
    over: Mutex<bool>,
    ended: Condvar,
    /// How long each look whether it goes on takes (a test's).
    #[cfg(test)]
    slowed: Duration,
}

impl Job {
    /// A new job on the project known by `key`.
    fn new(key: &Path, leftover: bool) -> Arc<Job> {
        #[cfg(not(test))]
        let _ = key;
        Arc::new(Job {
            leftover,
            #[cfg(test)]
            slowed: tests::SLOWED.lock().get(key).copied().unwrap_or_default(),
            ..Job::default()
        })
    }

    /// Whether the work goes on: neither called off here nor the project wanted by another window.
    fn on(&self) -> bool {
        #[cfg(test)]
        std::thread::sleep(self.slowed);
        if self.lent.lock().as_ref().is_some_and(Lent::wanted) {
            self.off.store(true, Ordering::Release);
        }
        !self.off.load(Ordering::Acquire)
    }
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
        let on = || job.on();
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
        *self.job.lent.lock() = None;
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
    let job = Job::new(&key, false);
    *job.lent.lock() = Some(Lent::of(&left.last.path));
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

/// How long the projects screen has shown before what ended apps left is seen to: it lists the
/// projects and makes their pictures first.
const LATER: Duration = Duration::from_secs(3);
/// How often it looks meanwhile whether it goes on.
const LOOK: Duration = Duration::from_millis(50);
/// How deep folders are followed for projects.
const MOST_DEPTH: usize = 16;

/// The round of [`leftovers`] under way: it is over as soon as this moves on.
static SHOWN: AtomicU64 = AtomicU64::new(0);

/// The projects screen shows the projects in `root`, none of them opening: those whose work lies in
/// changes beside their files, left so by an app that ended before it put them in, are made one whole
/// file again, one after the other, on a thread of its own and after a while. Called off at once as a
/// project opens ([`project_opens`]); the screen asks again when it shows again.
pub(crate) fn leftovers(root: PathBuf) {
    leftovers_after(root, LATER);
}

fn leftovers_after(root: PathBuf, later: Duration) {
    let round = SHOWN.fetch_add(1, Ordering::AcqRel) + 1;
    let on = move || SHOWN.load(Ordering::Acquire) == round;
    let started = std::thread::Builder::new().name("leftovers".into()).spawn(move || {
        let shown = Instant::now();
        while shown.elapsed() < later {
            if !on() {
                return;
            }
            std::thread::sleep(LOOK.min(later));
        }
        for path in split(&root) {
            // (one at a time, a project left a moment ago first)
            while on() && !UNDER_WAY.lock().is_empty() {
                std::thread::sleep(LOOK);
            }
            // (a project open already: the screen's word came late)
            if !on() || crate::held::any_in(&root) {
                return;
            }
            finish_leftover(&path, round);
        }
    });
    // (they stay as they are: each is read with its changes)
    if let Err(e) = started {
        log::warn!("no thread to put changes left beside their files into them: {e}");
    }
}

/// The projects in `root` and its folders with changes beside their files, those saved last first.
fn split(root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<(SystemTime, PathBuf)> = Vec::new();
    let mut folders = vec![(root.to_path_buf(), 0)];
    while let Some((folder, depth)) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            let at = entry.path();
            if kind.is_dir() {
                if depth < MOST_DEPTH {
                    folders.push((at, depth + 1));
                }
                continue;
            }
            let project = at.extension().is_some_and(|e| e.eq_ignore_ascii_case(projfile::EXTENSION));
            if !project {
                continue;
            }
            let changes = [projfile::changes::beside(&at), projfile::changes::before(&at)];
            if let Some(beside) = changes.iter().find_map(|c| std::fs::metadata(c).ok()) {
                found.push((beside.modified().unwrap_or(SystemTime::UNIX_EPOCH), at));
            }
        }
    }
    found.sort_by(|a, b| b.cmp(a));
    found.into_iter().map(|(_, path)| path).collect()
}

/// Puts the changes an ended app left beside the project file at `path` into it, when they hold work
/// and nobody has the project; not once `round` is over.
fn finish_leftover(path: &Path, round: u64) {
    let key = known_by(path);
    let job = Job::new(&key, true);
    {
        // (a round is ended before the jobs are looked through: this one is not begun, or found there)
        let mut jobs = UNDER_WAY.lock();
        if SHOWN.load(Ordering::Acquire) != round || jobs.contains_key(&key) {
            return;
        }
        jobs.insert(key.clone(), Arc::clone(&job));
    }
    // (found there before the project is held: whoever takes it meanwhile has this called off)
    let mut ends = Ends { key, job, hold: None };
    ends.hold = Hold::take_if_free(path);
    if ends.hold.is_none() {
        return;
    }
    *ends.job.lent.lock() = Some(Lent::of(path));
    if projfile::changes::work_beside(path) {
        let mut last = LastSave::of(path.to_path_buf());
        (last.changes, last.place) = (true, false);
        Left { last, project: None }.run(&ends.job);
    }
}

/// A project opens: no more thumbnails are drawn of those left (see [`draw_no_more`]), and what ended
/// apps left waits until the projects screen shows again.
pub(crate) fn project_opens() {
    draw_no_more();
    SHOWN.fetch_add(1, Ordering::AcqRel);
    for job in UNDER_WAY.lock().values().filter(|j| j.leftover) {
        job.off.store(true, Ordering::Release);
    }
}

/// Another project opens: no more thumbnails are drawn of those left, so that the memory they take is
/// let go of.
fn draw_no_more() {
    for job in UNDER_WAY.lock().values() {
        job.no_drawing.store(true, Ordering::Release);
    }
}

/// How long the app's end waits for the files of projects left (see [`app_ends`]): until they are
/// written, however big (a disk that hangs doesn't keep the app for ever). On a Mac a moment only: an
/// app that has yet to end holds up logging out there. (Elsewhere the system ends it then, and nothing
/// is lost by that.)
pub const LONGEST: Duration = Duration::from_secs(if cfg!(target_os = "macos") { 5 } else { 600 });

/// The app ends, its window gone: no more thumbnails are drawn, no more leftovers begun, and the files
/// of the projects left are written whole. The app started again meanwhile has any of them at once
/// when it wants it (see [`Lent`]).
pub fn app_ends() {
    draw_no_more();
    SHOWN.fetch_add(1, Ordering::AcqRel);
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
    use tooncraft_engine::projfile::changes::{Standing, beside, standing};

    use super::*;
    use crate::changes::tests::{Folder, alone, noise, opened, paint, pixels};
    use crate::held::{lent_of, lock_of};

    /// Projects whose jobs take this long for each look whether they go on, by what they are known by.
    pub(super) static SLOWED: Mutex<BTreeMap<PathBuf, Duration>> = Mutex::new(BTreeMap::new());

    /// Whether `what` comes about, however busy the PC.
    fn within(mut what: impl FnMut() -> bool) -> bool {
        let until = Instant::now() + Duration::from_secs(120);
        while Instant::now() < until {
            if what() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    /// The project at `path` painted on, saved, and the app ended before it is left; its pixels.
    fn worked_on(path: &Path) -> Vec<Vec<u8>> {
        let s = opened(path);
        paint(&s, 0, 100);
        s.save_timed().unwrap().unwrap();
        s.app_ends();
        assert_eq!(standing(path), Standing::Goes);
        pixels(&s)
    }

    fn under_way(path: &Path) -> bool {
        UNDER_WAY.lock().contains_key(&known_by(path))
    }

    /// An app that ends in the middle (or closes before a big file is written) leaves a project's last
    /// work beside its file, where an older version of the app, or a copy of the file made by hand,
    /// doesn't see it. It is put into the file while the projects screen shows, whether or not the
    /// project is ever opened again.
    #[test]
    fn what_an_ended_app_left_is_put_into_the_files_while_the_projects_screen_shows() {
        let dir = Folder::new("leftovers");
        std::fs::create_dir(dir.0.join("Shelf")).unwrap();
        let (one, two, looked) = (dir.project("One"), dir.0.join("Shelf").join("Two.tsproj"), dir.project("Looked"));
        std::fs::rename(dir.project("Two"), &two).unwrap();
        let work = [worked_on(&one), worked_on(&two)];
        assert!(alone(&one) != work[0] && alone(&two) != work[1]);
        // only looked at: nothing of it is missing in its file, which is left be
        let s = opened(&looked);
        s.go_to_frame(4);
        s.save_timed().unwrap().unwrap();
        s.app_ends();
        drop(s);
        let file = std::fs::read(&looked).unwrap();
        let modified = |p: &Path| std::fs::metadata(p).unwrap().modified().unwrap();
        let saved = modified(&beside(&one));
        // (the other tests' projects open meanwhile, and each ends the round)
        assert!(within(|| {
            leftovers_after(dir.0.clone(), Duration::ZERO);
            std::thread::sleep(Duration::from_millis(200));
            alone(&one) == work[0] && alone(&two) == work[1]
        }));
        assert!(within(|| modified(&one) == saved), "it says it was changed when it was saved, not now");
        assert!(finish(Duration::from_secs(120)));
        assert!(std::fs::read(&looked).unwrap() == file && standing(&looked) == Standing::Goes);
        assert!(!lent_of(&one).exists() && !lock_of(&one).exists());
        assert!(pixels(&opened(&one)) == work[0] && pixels(&opened(&two)) == work[1]);
    }

    /// A project opened while another's leftovers are put together has the disk for itself at once, and
    /// none are begun while it is open.
    #[test]
    fn a_project_that_opens_calls_off_what_is_done_with_the_leftovers() {
        let dir = Folder::new("called-off");
        let (left, other) = (dir.project("Left"), dir.project("Other"));
        let work = worked_on(&left);
        let file = std::fs::read(&left).unwrap();
        // (all of it takes several seconds)
        SLOWED.lock().insert(known_by(&left), Duration::from_millis(250));
        let begun = || {
            within(|| {
                if !under_way(&left) {
                    leftovers_after(dir.0.clone(), Duration::ZERO);
                    std::thread::sleep(Duration::from_millis(50));
                }
                under_way(&left) && lent_of(&left).exists()
            })
        };
        assert!(begun());
        let s = opened(&other);
        assert!(within(|| !under_way(&left)));
        assert!(std::fs::read(&left).unwrap() == file && standing(&left) == Standing::Goes);
        leftovers_after(dir.0.clone(), Duration::ZERO);
        std::thread::sleep(Duration::from_millis(300));
        assert!(!under_way(&left), "begun while a project is open");
        s.close_project().unwrap();
        // the project itself wanted in the middle of it
        assert!(begun());
        assert!(pixels(&opened(&left)) == work);
        assert!(std::fs::read(&left).unwrap() == file);
    }

    /// The app closed goes on until a big project's file is written (it used to give up after five
    /// seconds, and the project stayed in two files).
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_apps_end_waits_until_a_big_projects_file_is_written() {
        let dir = Folder::new("ends");
        let path = dir.project("Rigs");
        SLOWED.lock().insert(known_by(&path), Duration::from_millis(300));
        let s = opened(&path);
        paint(&s, 0, 100);
        let work = pixels(&s);
        s.close_project().unwrap();
        let asked = Instant::now();
        app_ends();
        assert!(asked.elapsed() > Duration::from_secs(5), "too quick to tell: {:?}", asked.elapsed());
        assert!(alone(&path) == work);
    }

    /// The app started again while the one closed still writes a project's file: it asks for the
    /// project, and the other lets go of it between two parts of the file, nothing lost.
    #[test]
    fn a_project_only_finished_here_is_let_go_of_when_another_window_asks_for_it() {
        let dir = Folder::new("asked");
        let path = dir.project("Rigs");
        let file = std::fs::read(&path).unwrap();
        SLOWED.lock().insert(known_by(&path), Duration::from_millis(250));
        let s = opened(&path);
        paint(&s, 0, 100);
        let work = pixels(&s);
        s.close_project().unwrap();
        assert!(lent_of(&path).exists() && lock_of(&path).exists());
        // (as the other window asks)
        std::fs::remove_file(lent_of(&path)).unwrap();
        assert!(within(|| !lock_of(&path).exists()));
        assert!(std::fs::read(&path).unwrap() == file);
        assert!(pixels(&opened(&path)) == work);
    }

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
