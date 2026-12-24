//! Files handed out where the user says (a finished export, projects exported), copied there on a
//! thread of their own: the window goes on being drawn, its progress moving, however slow the
//! drive. A copy is put in its place whole or not at all ([`copy_project_while`]); one let
//! go of ([`Copying`] dropped) stops at its next block and leaves nothing. A window closed meanwhile
//! waits for it ([`Copying::when_over`]); an app that ends all the same calls it off ([`end_all`]).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tooncraft_core::copy_project_while;

/// How long the app's end waits for copies called off to take away what they wrote (a drive that
/// answers no more would hold it for ever).
pub const LONGEST: Duration = Duration::from_secs(5);

/// The copies whose threads may still run.
static UNDER_WAY: Mutex<Vec<(Arc<Shared>, JoinHandle<()>)>> = Mutex::new(Vec::new());

type Hook = Box<dyn FnOnce() + Send>;

/// What a copy's thread and the window share.
#[derive(Default)]
struct Shared {
    /// How far it is, 0..1 (an f32's bits).
    fraction: AtomicU32,
    called_off: AtomicBool,
    /// Whether it is over, and what to run once it is.
    after: Mutex<(bool, Option<Hook>)>,
}

impl Shared {
    fn over(&self) {
        let hook = {
            let mut after = self.after.lock().unwrap_or_else(PoisonError::into_inner);
            after.0 = true;
            after.1.take()
        };
        if let Some(hook) = hook {
            hook();
        }
    }
}

/// Tells that a copy is over however its thread ends, a panic included.
struct Over(Arc<Shared>);

impl Drop for Over {
    fn drop(&mut self) {
        self.0.over();
    }
}

/// A copy under way; called off when dropped before it is over.
pub struct Copying {
    shared: Arc<Shared>,
    outcome: Receiver<Result<(), String>>,
    since: Instant,
}

impl Copying {
    /// Starts copying the file `from` to `to` (after those called off have stopped: one may still
    /// be taking away what it wrote there).
    pub fn start(from: PathBuf, to: PathBuf) -> Copying {
        let shared = Arc::new(Shared::default());
        let (tell, outcome) = channel();
        let before = take_called_off();
        #[cfg(test)]
        let gate = tests::GATE.with(std::cell::Cell::take);
        let s = Arc::clone(&shared);
        let spawned = std::thread::Builder::new().name("copy out".into()).spawn(move || {
            // (last of all: what came of it is told by then)
            let s = Over(s);
            let tell = tell;
            before.into_iter().for_each(|t| drop(t.join()));
            let copied = copy_project_while(&from, &to, |f| {
                s.0.fraction.store(f.to_bits(), Ordering::Release);
                #[cfg(test)]
                if f > 0.0
                    && let Some(gate) = &gate
                {
                    gate.pass();
                }
                !s.0.called_off.load(Ordering::Acquire)
            });
            if let Err(e) = &copied {
                log::error!("copying to {}: {e}", to.display());
            }
            let _ = tell.send(copied.map(|_| ()).map_err(|e| e.to_string()));
        });
        match spawned {
            Ok(thread) => {
                UNDER_WAY.lock().unwrap_or_else(PoisonError::into_inner).push((Arc::clone(&shared), thread));
            }
            // (nobody left to tell the outcome: not copied)
            Err(e) => log::error!("no thread to copy on: {e}"),
        }
        Copying { shared, outcome, since: Instant::now() }
    }

    /// How far it is, 0..1.
    pub fn fraction(&self) -> f32 {
        f32::from_bits(self.shared.fraction.load(Ordering::Acquire))
    }

    /// How long it has gone on.
    pub fn gone(&self) -> Duration {
        self.since.elapsed()
    }

    /// Once it is over: whether it was copied, or why not. Never waits.
    pub fn over(&self) -> Option<Result<(), String>> {
        match self.outcome.try_recv() {
            Ok(outcome) => Some(outcome),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("the copy stopped".into())),
        }
    }

    /// Runs `hook` once it is over, called off or not (at once when it is already).
    pub fn when_over(&self, hook: impl FnOnce() + Send + 'static) {
        {
            let mut after = self.shared.after.lock().unwrap_or_else(PoisonError::into_inner);
            if !after.0 {
                after.1 = Some(Box::new(hook));
                return;
            }
        }
        hook();
    }
}

impl Drop for Copying {
    fn drop(&mut self) {
        self.shared.called_off.store(true, Ordering::Release);
    }
}

/// The threads of the copies called off (or over), to be waited for.
fn take_called_off() -> Vec<JoinHandle<()>> {
    let mut under_way = UNDER_WAY.lock().unwrap_or_else(PoisonError::into_inner);
    let (gone, on): (Vec<_>, Vec<_>) = std::mem::take(&mut *under_way)
        .into_iter()
        .partition(|(s, t)| s.called_off.load(Ordering::Acquire) || t.is_finished());
    *under_way = on;
    gone.into_iter().map(|(_, t)| t).collect()
}

/// Waits until the copies called off have let go of their files (not on the window's thread).
pub fn wait_for_called_off() {
    take_called_off().into_iter().for_each(|t| drop(t.join()));
}

/// The app ends: every copy still under way is called off, and waited for (`longest` at most) to
/// take away what it wrote.
pub fn end_all(longest: Duration) {
    let all = std::mem::take(&mut *UNDER_WAY.lock().unwrap_or_else(PoisonError::into_inner));
    end(&all, longest);
}

fn end(copies: &[(Arc<Shared>, JoinHandle<()>)], longest: Duration) {
    copies.iter().for_each(|(s, _)| s.called_off.store(true, Ordering::Release));
    let until = Instant::now() + longest;
    while copies.iter().any(|(_, t)| !t.is_finished()) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]

    use std::cell::Cell;
    use std::path::Path;
    use std::sync::{Condvar, MutexGuard};

    use super::*;

    thread_local! {
        /// The hold on the next copy this thread starts.
        pub(crate) static GATE: Cell<Option<Arc<Gate>>> = const { Cell::new(None) };
    }

    /// Holds a copy's thread once its first block is written, until opened.
    #[derive(Debug, Default)]
    pub(crate) struct Gate {
        open: Mutex<bool>,
        moved: Condvar,
    }

    impl Gate {
        /// A minute at most: whoever waits for the thread meanwhile is what a test looks for.
        pub(super) fn pass(&self) {
            let open = self.open.lock().unwrap();
            let (_open, waited) = self.moved.wait_timeout_while(open, Duration::from_secs(60), |o| !*o).unwrap();
            assert!(!waited.timed_out(), "waited for while it was held");
        }

        pub(crate) fn open(&self) {
            *self.open.lock().unwrap() = true;
            self.moved.notify_all();
        }
    }

    /// The next copy this thread starts, held.
    pub(crate) fn hold_next() -> Arc<Gate> {
        let gate = Arc::new(Gate::default());
        GATE.with(|g| g.set(Some(Arc::clone(&gate))));
        gate
    }

    /// Copies are waited for by those after them: a test that holds one at a time.
    pub(crate) fn alone() -> MutexGuard<'static, ()> {
        static ALONE: Mutex<()> = Mutex::new(());
        ALONE.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A folder of `name`'s own, with a file of three blocks in it.
    pub(crate) fn made(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("tooncraft-copy-out-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let made = dir.join("made.bin");
        std::fs::write(&made, vec![7u8; 3 << 20]).unwrap();
        (dir, made)
    }

    pub(crate) fn beside(to: &Path) -> PathBuf {
        to.with_extension("bin.saving")
    }

    /// `done`, waited for.
    pub(crate) fn until(what: &str, mut done: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        while !done() {
            assert!(Instant::now() < end, "not in a minute: {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Let go of half-way, a copy leaves nothing, and one to the same place after it waits for it
    /// to be gone; who waits for either is told.
    #[test]
    fn a_copy_let_go_of_leaves_nothing_and_the_next_waits_for_it() {
        let _alone = alone();
        let (dir, from) = made("dropped");
        let to = dir.join("out.bin");
        let gate = hold_next();
        let first = Copying::start(from.clone(), to.clone());
        until("a block written", || first.fraction() > 0.0);
        assert!(first.over().is_none() && beside(&to).exists() && !to.exists());
        let (tell, told) = channel();
        let again = tell.clone();
        first.when_over(move || tell.send(1).unwrap());
        drop(first);
        let second = Copying::start(from, to.clone());
        second.when_over(move || again.send(2).unwrap());
        assert!(second.fraction() == 0.0 && told.try_recv().is_err(), "the window waited, or the second didn't");
        gate.open();
        assert_eq!(told.recv_timeout(Duration::from_secs(60)), Ok(1));
        assert_eq!(told.recv_timeout(Duration::from_secs(60)), Ok(2));
        assert_eq!(second.over(), Some(Ok(())));
        // over already: told at once
        let (tell, told) = channel();
        second.when_over(move || tell.send(()).unwrap());
        assert!(told.try_recv().is_ok());
        assert!(std::fs::read(&to).unwrap().len() == 3 << 20 && !beside(&to).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The app ending with a copy half-way: called off, and what it wrote gone before the end.
    #[test]
    fn the_apps_end_calls_a_copy_off_and_leaves_nothing_half_made() {
        let _alone = alone();
        let (dir, from) = made("end");
        let to = dir.join("out.bin");
        let gate = hold_next();
        let copy = Copying::start(from, to.clone());
        until("a block written", || copy.fraction() > 0.0);
        assert!(beside(&to).exists());
        let own = {
            let mut all = UNDER_WAY.lock().unwrap();
            let at = all.iter().position(|(s, _)| Arc::ptr_eq(s, &copy.shared)).unwrap();
            all.remove(at)
        };
        // a drive that answers no more isn't waited for for ever
        end(std::slice::from_ref(&own), Duration::ZERO);
        assert!(!own.1.is_finished());
        gate.open();
        end(std::slice::from_ref(&own), Duration::from_secs(60));
        assert!(own.1.is_finished() && !beside(&to).exists() && !to.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
