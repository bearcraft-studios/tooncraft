//! Saving the open project as work goes on.
//!
//! While a project file is open in the editor, a clock saves it every 30 seconds, as long as
//! anything in it changed since it was read or last saved, and sooner after a change: a save is
//! due [`SOON_SECONDS`] after the first change since the last save was seen, while saves are quick
//! (never sooner after the last one began than [`SAVE_SHARE`] times as long as it took, so a big
//! project or a slow device spends no more than a fifth of the time saving; the 30 seconds hold
//! all the same). An app that crashes, or that the system ends, loses only the work of the last
//! few seconds (see the tests' `most_lost`). The interfaces also save it when the app stops being
//! the one in front, when it goes to the background or closes, and on leaving the editor. A save
//! due while a pointer is down or the animation plays waits until they end (it is looked at again
//! every second), so a stroke is never saved half drawn and drawing and playback are rarely shared
//! with one; but for [`LONGEST_PUT_OFF_SECONDS`] at most, so an animation left playing (or a
//! finger left resting on the screen) can't keep the work unsaved until the app is ended. A save of a
//! big project writes only what changed, into a file kept beside the project's (see
//! [`crate::changes`]). Every save is whole: what it writes is written beside and then moved into
//! place, so a save cut short (the app killed mid-write) leaves the last one as it was. Saves never overlap: one waits
//! for the one before it to end. A save is due at once, too, whenever another clip opens (an
//! animation clip entered or left) and after an import put something in, as the project is saved
//! then. The interfaces call [`crate::Session::autosave`] off their own threads, so packing a big
//! project never holds up the screen.

use crate::{FileError, Session};

/// Seconds between saves.
pub const INTERVAL_SECONDS: f64 = 30.0;
/// How soon a save put off by a busy screen is looked at again.
pub const RETRY_SECONDS: f64 = 1.0;
/// The longest a busy screen puts off a save that is due: then it goes ahead all the same.
pub const LONGEST_PUT_OFF_SECONDS: f64 = 30.0;
/// Seconds after the first change since the last save (as the clock is looked at, every second)
/// before a save is due, sooner than the interval.
pub const SOON_SECONDS: f64 = 5.0;
/// A save is never due sooner after the last one began than this many times as long as that one
/// took (the interval aside): saves take a fifth of the time at most, however big the project or
/// slow the device.
pub const SAVE_SHARE: f64 = 5.0;

/// What the editor shows while leaving it waits on the project's save: nothing for a quick save,
/// then (on a slow device, or a big project) `text`, so that the wait never looks like a Projects
/// button doing nothing; the editor takes no input meanwhile, so nothing done after the save
/// began is left out of it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LeavingNotice {
    /// How long the save goes on before the notice shows.
    pub after_ms: u64,
    pub text: String,
}

/// See [`LeavingNotice`].
#[uniffi::export]
pub fn leaving_notice() -> LeavingNotice {
    LeavingNotice { after_ms: 300, text: "Saving…".to_owned() }
}

#[uniffi::export]
impl Session {
    /// The words of [`LeavingNotice`] now: how far the save is as well, once it has got anywhere (the
    /// interface asks again while the notice shows).
    pub fn leaving_text(&self) -> String {
        let text = leaving_notice().text;
        match self.shared.save_done.load(std::sync::atomic::Ordering::Relaxed) / 10 {
            0 => text,
            done => format!("{text} {done}%"),
        }
    }
}

/// The clock: when the next save is due (the session's clock), while a project file is open.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Autosave {
    /// The interval's: a whole interval from the opening or the last save.
    next: Option<f64>,
    /// When a busy screen first put off the save due now.
    put_off: Option<f64>,
    /// Nothing is due before this while a busy screen puts a save off.
    hold: Option<f64>,
    /// The project's changes as last looked at (the editor's revision but for the view's moves
    /// and playback's steps), and when one since the last save was first seen.
    seen: Option<u64>,
    changed: Option<f64>,
    /// When the last save began, and how long the last that wrote the file took (seconds).
    began: Option<f64>,
    took: f64,
    /// The clip open as last looked at: the scene, and the animation clip entered in it if any.
    clip: Option<(usize, Option<tooncraft_engine::project::Id>)>,
}

impl Autosave {
    /// A project file opened at `now`, its changes at `revision`: its first save is due a whole
    /// interval on, or sooner once it changes.
    pub(crate) fn open(&mut self, now: f64, revision: u64) {
        *self = Self { next: Some(now + INTERVAL_SECONDS), seen: Some(revision), ..Self::default() };
    }

    /// The project let go of: nothing more is due.
    pub(crate) fn close(&mut self) {
        *self = Self::default();
    }

    /// A scene opened (which saves the project at once): the next save is due `now`, while a
    /// project file is open.
    pub(crate) fn due_now(&mut self, now: f64) {
        if self.next.is_some() {
            self.next = Some(now);
        }
    }

    /// The project's changes looked at, at `now` (`revision`, see [`Autosave::seen`]): a change
    /// since the last look, the first since the last save, makes a save due soon.
    pub(crate) fn look(&mut self, now: f64, revision: u64) {
        if self.next.is_none() || self.seen == Some(revision) {
            return;
        }
        self.seen = Some(revision);
        self.changed.get_or_insert(now);
    }

    /// The clip open in the editor as looked at, at `now` (the scene `clip.0`, the animation clip
    /// `clip.1` entered in it): another than at the last look makes a save due at once, as the
    /// project is saved whenever another clip opens (a symbol entered or left, the breadcrumb, a
    /// clip of the Library edited or made).
    pub(crate) fn look_at_clip(&mut self, now: f64, clip: (usize, Option<tooncraft_engine::project::Id>)) {
        if self.next.is_none() {
            return;
        }
        if self.clip.is_some_and(|was| was != clip) {
            self.next = Some(now);
        }
        self.clip = Some(clip);
    }

    /// The last save that wrote the file took `seconds`: the next is spaced by it.
    pub(crate) fn took(&mut self, seconds: f64) {
        if seconds.is_finite() {
            self.took = seconds.max(0.0);
        }
    }

    /// When the next save is due, none with no project file open.
    fn due_at(&self) -> Option<f64> {
        let next = self.next?;
        let soon = self.changed.map(|changed| {
            let spaced = self.began.map_or(f64::NEG_INFINITY, |began| began + SAVE_SHARE * self.took);
            (changed + SOON_SECONDS).max(spaced)
        });
        let at = soon.map_or(next, |soon| soon.min(next));
        Some(self.hold.map_or(at, |hold| at.max(hold)))
    }

    /// Seconds from `now` until the next save is due (0 when it is), none with no project file open.
    pub(crate) fn due(&self, now: f64) -> Option<f64> {
        self.due_at().map(|at| (at - now).max(0.0))
    }

    /// Whether a save goes ahead at `now` (`busy` while a pointer is down or the animation plays):
    /// when one is due and the screen isn't busy, and the clock moves on a whole interval. A busy
    /// screen puts it off by [`RETRY_SECONDS`], for [`LONGEST_PUT_OFF_SECONDS`] at most.
    pub(crate) fn take(&mut self, now: f64, busy: bool) -> bool {
        let Some(at) = self.due_at() else { return false };
        if now < at {
            return false;
        }
        if busy {
            let since = *self.put_off.get_or_insert(now);
            if now - since < LONGEST_PUT_OFF_SECONDS {
                self.hold = Some(now + RETRY_SECONDS);
                return false;
            }
        }
        self.put_off = None;
        self.hold = None;
        self.changed = None;
        self.began = Some(now);
        self.next = Some(now + INTERVAL_SECONDS);
        true
    }
}

#[uniffi::export]
impl Session {
    /// Seconds until the open project's next save is due (0 when it is): call
    /// [`Session::autosave`] then. None while no project file is open in the editor. Look every
    /// second at most: a change makes a save due soon.
    pub fn autosave_due(&self) -> Option<f64> {
        let now = self.shared.now();
        // looked at every second: the state alone, nothing else woken
        let mut st = self.shared.state.lock();
        let revision = st.editor.heard_revision();
        st.autosave.look(now, revision);
        let clip = (st.editor.scene_index(), st.editor.open_symbol());
        st.autosave.look_at_clip(now, clip);
        st.autosave.due(now)
    }

    /// The clock's save: the open project saved back to its file when a save is due, the screen
    /// isn't busy (no pointer down, the animation not playing; else it is put off a second) and
    /// anything changed. True when it wrote the file. Call it off the interface's thread: packing a
    /// big project takes a while, though the session is held only while it is copied.
    pub fn autosave(&self) -> Result<bool, FileError> {
        let now = self.shared.now();
        let go = {
            let mut st = self.shared.state.lock();
            let revision = st.editor.heard_revision();
            st.autosave.look(now, revision);
            let clip = (st.editor.scene_index(), st.editor.open_symbol());
            st.autosave.look_at_clip(now, clip);
            let busy = st.touches.any_down() || st.editor.playing();
            st.autosave.take(now, busy)
        };
        if !go {
            return Ok(false);
        }
        // as `Session::save`, with how long it took to space the next by
        self.with(crate::settings_api::keep_settings);
        let saved = self.save_timed()?;
        if let Some(times) = saved {
            self.shared.state.lock().autosave.took(times.whole.as_secs_f64());
        }
        Ok(saved.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Phase, PointerEvent, PointerKind, TimelineInfo};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};
    use tooncraft_engine::project::Project;
    use tooncraft_engine::projfile::EditState;

    fn pen(s: &Session, phase: Phase, x: f32, y: f32) {
        s.pointer(PointerEvent {
            id: 1,
            phase,
            kind: PointerKind::Pen,
            x,
            y,
            pressure: 0.5,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: 0.0,
        });
    }

    fn stroke(s: &Session, y: f32) {
        pen(s, Phase::Down, 100.0, y);
        pen(s, Phase::Move, 150.0, y);
        pen(s, Phase::Up, 200.0, y);
    }

    /// The clock's next save made due now (a busy screen's put-off over).
    fn make_due(s: &Session) {
        s.with(|st| {
            if st.autosave.next.is_some() {
                st.autosave.next = Some(0.0);
                st.autosave.hold = None;
            }
        });
    }

    fn painted(t: &TimelineInfo) -> usize {
        t.rows.iter().flat_map(|r| &r.cells).filter(|c| !c.clear).count()
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tooncraft-autosave-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A project file of a `w` × `h` canvas at `path`, its one row empty.
    fn new_file(path: &Path, w: u32, h: u32) {
        Session::with_canvas(w, h, 12).save_project(path.to_string_lossy().into_owned()).unwrap();
    }

    /// The project at `path` opened in a new session (its screen set up first: the screen's size
    /// changing after counts as a change, which makes a save due soon).
    fn opened(path: &Path) -> std::sync::Arc<Session> {
        let s = Session::new();
        s.set_viewport(300.0, 200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        s.open_project(path.to_string_lossy().into_owned()).unwrap();
        s
    }

    #[test]
    fn a_save_cut_short_keeps_the_last_good_project_and_the_next_save_mends_it() {
        let dir = folder("cut");
        let path = dir.join("Cut.tsproj");
        let beside = dir.join("Cut.tsproj.saving");
        new_file(&path, 200, 100);
        let s = opened(&path);
        stroke(&s, 50.0);
        assert!(s.save_timed().unwrap().is_some());
        let good = std::fs::read(&path).unwrap();
        // more work, then a save killed halfway through writing the file
        s.add_drawing();
        stroke(&s, 80.0);
        crate::CUT_SHORT.with(|c| c.set(Some(good.len() / 2)));
        assert!(s.save_timed().is_err());
        // the project file is the last good one, whole; the half-written one lies beside it
        assert_eq!(std::fs::read(&path).unwrap(), good);
        assert!(beside.exists());
        // the app killed now and opened again: the last good project, nothing lost of it
        let back = opened(&path);
        assert_eq!(painted(&back.timeline()), 1);
        drop(back);
        // the app went on instead: the next save writes everything, and the leftover goes
        let saved = s.save_timed().unwrap().unwrap();
        // (the new picture was packed by the save cut short: what it packed is kept all the same)
        assert_eq!(saved.packed, 0);
        assert!(!beside.exists());
        let back = opened(&path);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(painted(&back.timeline()), 2);
    }

    #[test]
    fn a_save_packs_again_only_the_pictures_painted_since_the_last() {
        let dir = folder("packs");
        let path = dir.join("Packs.tsproj");
        new_file(&path, 400, 300);
        let s = opened(&path);
        for y in [70.0, 90.0, 110.0, 130.0] {
            s.add_drawing();
            stroke(&s, y);
        }
        let first = s.save_timed().unwrap().unwrap();
        // nothing painted since: nothing saved
        assert!(s.save_timed().unwrap().is_none());
        // one drawing painted again: that one picture packed, the other three as they were
        stroke(&s, 100.0);
        let second = s.save_timed().unwrap().unwrap();
        // a change that paints nothing (a row renamed): no picture packed
        s.rename_layer(0, "Walk".into());
        let third = s.save_timed().unwrap().unwrap();
        println!("pictures packed: {} then {} then {}", first.packed, second.packed, third.packed);
        assert_eq!((first.packed, second.packed, third.packed), (4, 1, 0));
        // and everything comes back as it was painted
        let before = s.timeline();
        let back = opened(&path);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(painted(&back.timeline()), painted(&before));
        assert_eq!(painted(&before), 4);
        let pixels = |s: &Session| s.with(|st| st.editor.project.clone());
        let (a, b) = (pixels(&s), pixels(&back));
        let layers = |p: &Project| -> Vec<Vec<u8>> {
            p.scenes[0]
                .layers
                .iter()
                .flat_map(|r| &r.drawings)
                .flat_map(|d| &d.layers)
                .filter_map(|l| l.pixels.cropped().map(|c| c.1))
                .collect()
        };
        assert_eq!(layers(&a), layers(&b));
    }

    #[test]
    fn the_clock_saves_the_work_and_an_app_killed_after_finds_it_on_reopening() {
        let dir = folder("kill");
        let path = dir.join("Walk.tsproj");
        new_file(&path, 200, 100);
        let s = opened(&path);
        // the first save is due 30 seconds after the opening
        assert!(s.autosave_due().is_some_and(|d| (29.0..=30.0).contains(&d)), "{:?}", s.autosave_due());
        assert!(!s.autosave().unwrap());
        // due while the pen is down: put off a second, nothing written
        pen(&s, Phase::Down, 100.0, 100.0);
        pen(&s, Phase::Move, 150.0, 100.0);
        make_due(&s);
        assert!(!s.autosave().unwrap());
        assert!(s.autosave_due().is_some_and(|d| d > 0.9 && d <= 1.0), "{:?}", s.autosave_due());
        pen(&s, Phase::Up, 200.0, 100.0);
        make_due(&s);
        assert!(s.autosave().unwrap());
        assert!(s.autosave_due().is_some_and(|d| d > 29.0), "{:?}", s.autosave_due());
        // nothing changed since: the clock moves on, nothing is written
        make_due(&s);
        assert!(!s.autosave().unwrap());
        // playing puts it off too
        s.add_drawing();
        stroke(&s, 80.0);
        s.play_pause();
        make_due(&s);
        assert!(!s.autosave().unwrap());
        s.play_pause();
        make_due(&s);
        assert!(s.autosave().unwrap());
        let before = s.timeline();
        // the app killed: no close, no save of its own
        drop(s);
        let back = opened(&path);
        let left = names_in(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(painted(&back.timeline()), 2);
        assert_eq!(painted(&before), 2);
        // the project, its lock while it is open, and the save before it kept beside it: nothing
        // half written
        assert_eq!(left, ["Walk.tsproj", "Walk.tsproj.open", "Walk.tsproj.previous"]);
    }

    /// The names of what is in `dir`, in order.
    fn names_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> =
            std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn nothing_is_due_without_a_project_file_or_after_leaving_the_editor() {
        let s = Session::with_canvas(200, 100, 12);
        assert_eq!(s.autosave_due(), None);
        assert!(!s.autosave().unwrap());
        // a project from bytes has no file to go back to
        s.open_project_file(s.project_file().unwrap()).unwrap();
        assert_eq!(s.autosave_due(), None);
        let dir = folder("closed");
        let path = dir.join("Closed.tsproj");
        new_file(&path, 200, 100);
        let s = opened(&path);
        assert!(s.autosave_due().is_some());
        s.close_project().unwrap();
        assert_eq!(s.autosave_due(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saves_from_several_threads_at_once_never_mix() {
        let dir = folder("threads");
        let path = dir.join("Busy.tsproj");
        new_file(&path, 400, 300);
        let s = opened(&path);
        let mut wrote = Vec::new();
        for round in 0..6u32 {
            // each stroke on the canvas (it is fitted inside the view, the top rows of the view off it)
            stroke(&s, 70.0 + round as f32 * 15.0);
            let saves: Vec<_> = (0..4)
                .map(|_| {
                    let s = std::sync::Arc::clone(&s);
                    std::thread::spawn(move || s.save().unwrap())
                })
                .collect();
            // one of the four writes what changed; the others wait for it and find nothing new
            wrote.push(saves.into_iter().map(|t| t.join().unwrap()).filter(|w| *w).count());
        }
        let pixels =
            |s: &Session| s.with(|st| st.editor.project.scenes[0].layers[0].drawings[0].layers[0].pixels.clone());
        let back = opened(&path);
        let left = names_in(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(wrote, [1; 6]);
        // the file holds every stroke, as the session has them
        assert!(pixels(&back) == pixels(&s));
        // the project, its lock while it is open, and the save before it kept beside it: nothing
        // half written
        assert_eq!(left, ["Busy.tsproj", "Busy.tsproj.open", "Busy.tsproj.previous"]);
    }

    /// Every file under `dir` a write left half made (beside the file it was for).
    fn half_made(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir).unwrap().map(Result::unwrap) {
            let p = e.path();
            if p.is_dir() {
                out.extend(half_made(&p));
            } else if p.to_string_lossy().ends_with(".saving") || p.to_string_lossy().ends_with(".new") {
                out.push(p);
            }
        }
        out
    }

    #[test]
    fn a_full_disk_never_takes_the_app_down_loses_nothing_drawn_and_leaves_no_half_files() {
        let dir = folder("full");
        let path = dir.join("Full.tsproj");
        new_file(&path, 200, 100);
        let s = opened(&path);
        s.set_settings_folder(dir.join("settings").to_string_lossy().into_owned());
        s.set_palette_folder(dir.join("palettes").to_string_lossy().into_owned());
        let library = crate::ProjectLibrary::new(dir.join("projects").to_string_lossy().into_owned());
        stroke(&s, 100.0);
        assert!(s.save().unwrap());
        let before = std::fs::read(&path).unwrap();
        // the disk fills: each write finds room for 100 bytes only
        crate::NO_SPACE.with(|n| n.set(Some(100)));
        s.add_drawing();
        stroke(&s, 60.0);
        // the save fails softly and is told once, the file as last saved
        assert!(matches!(s.save(), Err(FileError::Io { .. })));
        assert!(s.save_trouble().is_some());
        make_due(&s);
        assert!(s.autosave().is_err());
        assert!(s.save_trouble().is_none(), "told once until a save works");
        // picking colours, palettes and settings keep what they can, never failing the app
        s.set_colour_hex("#12ab34".into());
        s.colour_picker_closed();
        s.add_palette();
        s.set_colour_hex("#ff8800".into());
        s.colour_picker_closed();
        // a new project can't be made: said so, nothing left of it
        let made = library.create(crate::library::ProjectConfig {
            name: "New".into(),
            width: 200,
            height: 100,
            fps: 12,
            keyframing: false,
        });
        assert!(made.is_err());
        let half = half_made(&dir);
        let unchanged = std::fs::read(&path).unwrap() == before;
        // room again: the next save keeps everything drawn, and the work goes on as it was
        crate::NO_SPACE.with(|n| n.set(None));
        assert!(s.save().unwrap());
        assert!(s.save_trouble().is_none());
        let back = opened(&path);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(half.is_empty(), "{half:?}");
        assert!(unchanged);
        assert_eq!(painted(&back.timeline()), 2);
    }

    #[test]
    fn a_new_project_saved_as_the_app_left_opens_again_whole_after_the_system_ends_the_app() {
        let dir = folder("ended");
        let projects = dir.join("projects").to_string_lossy().into_owned();
        let library = crate::ProjectLibrary::new(projects.clone());
        let path = library
            .create(crate::library::ProjectConfig {
                name: "Walk".into(),
                width: 200,
                height: 100,
                fps: 12,
                keyframing: false,
            })
            .unwrap();
        let s = opened(Path::new(&path));
        library.settled();
        // things put in its timeline: a drawing, and a second on a frame of its own
        stroke(&s, 40.0);
        s.add_drawing();
        stroke(&s, 60.0);
        let drawn = s.timeline();
        assert_eq!(painted(&drawn), 2);
        // the save as the app left the front, then the system ends the app: nothing else of it runs
        // (no close, no destructor)
        assert!(s.save().unwrap());
        std::mem::forget(s);
        std::mem::forget(library);
        // the next run finds the project it left and opens it, its timeline as drawn
        let next = crate::ProjectLibrary::new(projects);
        let found = next.reopen();
        let back = opened(Path::new(&path));
        let timeline = back.timeline();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(found, Some(path));
        assert_eq!(painted(&timeline), 2);
        assert_eq!(timeline.length, drawn.length);
        let cells = |t: &TimelineInfo| {
            t.rows.iter().map(|r| r.cells.iter().map(|c| (c.start, c.length)).collect::<Vec<_>>()).collect::<Vec<_>>()
        };
        assert_eq!(cells(&timeline), cells(&drawn));
    }

    #[test]
    fn a_save_cut_off_mid_write_leaves_the_last_whole_project() {
        let dir = folder("halfway");
        let path = dir.join("Half.tsproj");
        new_file(&path, 200, 100);
        let s = opened(&path);
        stroke(&s, 100.0);
        assert!(s.save().unwrap());
        // a save killed mid-write leaves its half-written file beside the project's
        let whole = std::fs::read(&path).unwrap();
        let beside = dir.join("Half.tsproj.saving");
        std::fs::write(&beside, &whole[..whole.len() / 2]).unwrap();
        drop(s);
        // the project opens as last saved, and the library lists it alone
        let back = opened(&path);
        assert_eq!(painted(&back.timeline()), 1);
        let library = crate::ProjectLibrary::new(dir.to_string_lossy().into_owned());
        let ids: Vec<String> = library.view().items.iter().map(|i| i.id.clone()).collect();
        // the next save writes over the half file and moves it into place
        back.add_drawing();
        stroke(&back, 60.0);
        assert!(back.save().unwrap());
        let half_left = beside.exists();
        let again = opened(&path);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(ids.iter().filter(|i| i.contains("Half")).collect::<Vec<_>>(), ["Half.tsproj"]);
        assert!(!half_left);
        assert_eq!(painted(&again.timeline()), 2);
    }

    /// The folder of the project open renamed from outside (the system's file manager, another app).
    /// Windows refuses that while the lock of the project open lies in it, and the project goes on
    /// where it was; elsewhere the folder goes, and is made again by the save.
    #[test]
    fn a_project_whose_folder_was_renamed_from_outside_is_still_saved() {
        let dir = folder("renamed");
        let inside = dir.join("Scenes");
        std::fs::create_dir_all(&inside).unwrap();
        let path = inside.join("Walk.tsproj");
        new_file(&path, 200, 100);
        let s = opened(&path);
        stroke(&s, 50.0);
        assert!(s.save().unwrap());
        let renamed = std::fs::rename(&inside, dir.join("Shots"));
        assert_eq!(renamed.is_err(), cfg!(windows), "{renamed:?}");
        s.add_drawing();
        stroke(&s, 80.0);
        // must-fail: with no folder to write in every save failed, and leaving lost the drawing
        let saved = s.save();
        let trouble = s.save_trouble().is_some();
        let kept = path.is_file().then(|| painted(&opened(&path).timeline()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(matches!(saved, Ok(true)), "{saved:?}");
        assert!(!trouble);
        assert_eq!(kept, Some(2));
    }

    /// The folder of the project open taken away from outside: the next save makes it again, all the
    /// work in it, and the project is held there again, so that no other window opens it too.
    #[test]
    fn a_project_whose_folder_was_taken_away_is_saved_and_held_where_it_was() {
        let dir = folder("taken");
        let inside = dir.join("Scenes");
        std::fs::create_dir_all(&inside).unwrap();
        let path = inside.join("Walk.tsproj");
        new_file(&path, 200, 100);
        let s = opened(&path);
        stroke(&s, 50.0);
        assert!(s.save().unwrap());
        std::fs::remove_dir_all(&inside).unwrap();
        s.add_drawing();
        stroke(&s, 80.0);
        let saved = s.save();
        let names = path.is_file().then(|| names_in(&inside));
        let kept = path.is_file().then(|| {
            let back = opened(&path);
            let shown = painted(&back.timeline());
            back.close_project().unwrap();
            shown
        });
        // (as another window asks: nobody else gets the lock)
        let other = std::fs::File::options().read(true).write(true).open(crate::held::lock_of(&path));
        let free = other.map(|f| f.try_lock().is_ok());
        s.close_project().unwrap();
        let after = names_in(&inside);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(matches!(saved, Ok(true)), "{saved:?}");
        assert_eq!(names.unwrap(), ["Walk.tsproj", "Walk.tsproj.open"]);
        assert_eq!(kept, Some(2));
        assert!(matches!(free, Ok(false)), "{free:?}");
        assert!(!after.contains(&"Walk.tsproj.open".to_owned()), "{after:?}");
    }

    /// A line drawing (`w` × `h` premultiplied RGBA): rings and strokes over a third of it, as an
    /// animation drawing has, different for each `seed`.
    fn line_art(w: u32, h: u32, seed: u32) -> Vec<u8> {
        let mut px = vec![0u8; (w * h * 4) as usize];
        let (cx, cy) = ((w / 2 + seed * 7 % 200) as f32, (h / 2) as f32);
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = (x as f32 - cx, y as f32 - cy);
                let r = (dx * dx + dy * dy).sqrt();
                let ring = (r % 60.0) < 3.0 && r < h as f32 / 2.5;
                let line = ((x + y * 2 + seed) % 97) < 2 && y > h / 3 && y < h * 2 / 3;
                if ring || line {
                    let i = ((y * w + x) * 4) as usize;
                    px[i..i + 4].copy_from_slice(&[20, 20, (seed % 255) as u8, 255]);
                }
            }
        }
        px
    }

    /// A project of `rows` rows of `drawings` one-frame drawings each, every one a line drawing.
    fn big_project(w: u32, h: u32, rows: u32, drawings: u32) -> Project {
        let mut p = Project::new("Big", w, h, 24);
        let mut layers = Vec::new();
        for r in 0..rows {
            let mut row = p.new_animation_layer(&format!("Layer {}", r + 1));
            row.drawings.clear();
            for f in 0..drawings {
                let mut d = p.new_drawing(f + 1, 1);
                if let Some(l) = d.layers.first_mut() {
                    l.pixels.paste(0, 0, w, h, &line_art(w, h, r * 1000 + f));
                }
                row.drawings.push(d);
            }
            layers.push(row);
        }
        if let Some(scene) = p.scenes.first_mut() {
            scene.layers = layers;
        }
        p
    }

    /// Times saves of a big project: drawn in this session (every picture packed at each save), a
    /// stroke later, and opened from its file with a stroke added (pictures as read kept as they
    /// were).
    fn time_saves(w: u32, h: u32, rows: u32, drawings: u32) -> [crate::SaveTimes; 3] {
        let dir = folder(&format!("big-{w}-{rows}-{drawings}"));
        let path = dir.join("Big.tsproj");
        new_file(&path, w, h);
        let s = opened(&path);
        // the whole project put in as if drawn since it was opened
        let p = big_project(w, h, rows, drawings);
        s.with(|st| st.editor.open(p, &EditState::default()));
        let drawn = s.save_timed().unwrap().unwrap();
        stroke(&s, 50.0);
        let again = s.save_timed().unwrap().unwrap();
        drop(s);
        let s = opened(&path);
        // (the pictures the open unpacks ahead on worker threads unpacked first: the save alone timed)
        while tooncraft_engine::unpack::unpacking() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        stroke(&s, 60.0);
        let reopened = s.save_timed().unwrap().unwrap();
        // kept for a device's own measure when asked
        if let Some(out) = std::env::var_os("TOONCRAFT_BIG_OUT") {
            std::fs::copy(&path, out).unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
        [drawn, again, reopened]
    }

    #[test]
    fn a_save_holds_the_session_only_while_the_project_is_copied() {
        // 3 rows of 12 drawings of 640 × 360 (a test build is slow: the release figures are the
        // ignored test below)
        let [drawn, again, reopened] = time_saves(640, 360, 3, 12);
        println!("drawn {drawn:?}\nagain {again:?}\nreopened {reopened:?}");
        for t in [drawn, again, reopened] {
            assert!(t.held < Duration::from_millis(50), "{t:?}");
            assert!(t.held * 10 < t.whole, "{t:?}");
        }
        // pictures as read aren't packed again, and a save after one stroke packs one picture
        assert!(again.packed <= 1 && reopened.packed <= 1, "{again:?} {reopened:?}");
        // and a save of an opened project, its pictures written as the file had them, costs about
        // what a save packing one picture does in the session that drew them (a test build, the
        // PC: first 60-81 ms, again 53-69, reopened 66-78; packing every picture is no longer
        // what a first save mostly costs, so the first is no yardstick)
        assert!(reopened.whole < again.whole * 2, "{reopened:?} {again:?}");
    }

    /// The child of [`saves_killed_mid_write_always_leave_a_whole_project`]: opens the project file
    /// named by `TOONCRAFT_SAVER` and saves it again and again, a stroke more each time, saying
    /// "saved N" after each. Does nothing when run on its own.
    #[test]
    #[ignore = "run by saves_killed_mid_write_always_leave_a_whole_project"]
    fn saver_child() {
        let Some(path) = std::env::var_os("TOONCRAFT_SAVER") else { return };
        let s = opened(Path::new(&path));
        for n in 0..10_000u32 {
            stroke(&s, 10.0 + (n % 80) as f32);
            s.save().unwrap();
            println!("saved {n}");
        }
    }

    #[test]
    fn saves_killed_mid_write_always_leave_a_whole_project() {
        use std::io::BufRead;
        let dir = folder("killed");
        let path = dir.join("Killed.tsproj");
        // a project of some size, so that its file takes a while to write
        let s = Session::with_canvas(1280, 720, 12);
        s.with(|st| st.editor.open(big_project(1280, 720, 1, 12), &EditState::default()));
        s.save_project(path.to_string_lossy().into_owned()).unwrap();
        drop(s);
        let exe = std::env::current_exe().unwrap();
        let mut beside_left = 0;
        for k in 0..8u64 {
            let mut child = std::process::Command::new(&exe)
                .args(["autosave::tests::saver_child", "--exact", "--ignored", "--nocapture", "--test-threads=1"])
                .env("TOONCRAFT_SAVER", &path)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap();
            // after its first save, killed at a different moment each time
            let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
            let first = lines.find(|l| l.as_ref().is_ok_and(|l| l.starts_with("saved")));
            assert!(first.is_some(), "the saver never saved");
            std::thread::sleep(Duration::from_millis(7 + k * 23));
            child.kill().unwrap();
            child.wait().unwrap();
            drop(lines);
            if dir.join("Killed.tsproj.saving").exists() {
                beside_left += 1;
            }
            // whatever moment it was killed at, the project opens whole
            let back = Session::new();
            back.open_project(path.to_string_lossy().into_owned()).unwrap();
            assert_eq!(back.timeline().rows.len(), 1);
            assert!(painted(&back.timeline()) >= 12);
        }
        let _ = std::fs::remove_dir_all(&dir);
        println!("{beside_left} of 8 kills came while a file was being written");
    }

    /// The figures for a big project, in a release build:
    /// `cargo test --release -p tooncraft-core --lib big_project_save_times -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement: run in a release build"]
    fn big_project_save_times() {
        // 3 rows of 100 drawings, 1920 × 1080: 300 line drawings
        let started = Instant::now();
        let [drawn, again, reopened] = time_saves(1920, 1080, 3, 100);
        println!("built and saved in {:?}", started.elapsed());
        println!("drawn this session: {drawn:?}\na stroke later: {again:?}\nreopened, a stroke: {reopened:?}");
        for t in [drawn, again, reopened] {
            assert!(t.held < Duration::from_millis(50), "{t:?}");
        }
    }

    #[test]
    fn saves_come_every_30_seconds_from_the_opening_and_wait_for_a_busy_screen() {
        let mut a = Autosave::default();
        // no project file open: nothing due, nothing taken
        assert_eq!(a.due(5.0), None);
        assert!(!a.take(100.0, false));
        a.open(10.0, 0);
        assert_eq!(a.due(10.0), Some(30.0));
        assert_eq!(a.due(25.0), Some(15.0));
        assert!(!a.take(39.9, false));
        // due at 40: a stroke under way puts it off a second at a time
        assert_eq!(a.due(41.0), Some(0.0));
        assert!(!a.take(40.0, true));
        assert_eq!(a.due(40.0), Some(1.0));
        assert!(!a.take(40.5, false));
        assert!(!a.take(41.0, true));
        assert!(a.take(42.0, false));
        // then a whole interval on from the save
        assert_eq!(a.due(42.0), Some(30.0));
        assert!(!a.take(71.0, false));
        assert!(a.take(72.0, false));
        a.close();
        assert_eq!(a.due(200.0), None);
        assert!(!a.take(200.0, false));
    }

    /// An animation left playing, or a finger left resting on the screen, kept every save off
    /// for as long as it lasted: work of many minutes lost when the app was then ended.
    #[test]
    fn a_busy_screen_puts_a_save_off_for_30_seconds_at_most() {
        let mut a = Autosave::default();
        a.open(0.0, 0);
        // due at 30; busy from then on, looked at every second
        let mut saved_at = None;
        for t in 30..200 {
            if a.take(f64::from(t), true) {
                saved_at = Some(t);
                break;
            }
        }
        assert_eq!(saved_at, Some(60));
        // the next a whole interval on, and put off afresh
        assert_eq!(a.due(60.0), Some(30.0));
        assert!(!a.take(90.0, true));
        assert!(!a.take(119.0, true));
        assert!(a.take(120.0, true));
        // a screen no longer busy between: the put-off starts again at the next due save
        assert!(!a.take(150.0, true));
        assert!(a.take(151.0, false));
        assert!(!a.take(181.0, true));
        assert!(!a.take(210.0, true));
        assert!(a.take(211.0, true));
        // left and opened again: nothing put off carried over
        a.close();
        a.open(300.0, 0);
        assert!(!a.take(330.0, true));
        assert_eq!(a.put_off, Some(330.0));
    }

    /// The session's clock moved on `seconds` (as far as saves go).
    fn age(s: &Session, seconds: f64) {
        s.with(|st| {
            let a = &mut st.autosave;
            for t in [&mut a.next, &mut a.put_off, &mut a.hold, &mut a.changed, &mut a.began] {
                *t = t.map(|t| t - seconds);
            }
        });
    }

    /// The clock's saves as the interface makes them: a look every second, for `seconds`. The
    /// seconds from the start at which one wrote the file.
    fn tick(s: &Session, seconds: u32) -> Vec<u32> {
        (1..=seconds)
            .filter(|_| {
                age(s, 1.0);
                s.autosave().unwrap()
            })
            .collect()
    }

    /// A new project drawn in, then the app ended with no save of its own (killed from the
    /// recent apps, or by the system): everything drawn more than a save's interval before is
    /// there on the next run, playing the animation all the while included.
    #[test]
    fn a_new_project_with_strokes_survives_a_kill_once_the_clock_has_had_its_time() {
        let dir = folder("new-killed");
        let projects = dir.join("projects").to_string_lossy().into_owned();
        let library = crate::ProjectLibrary::new(projects.clone());
        let path = library
            .create(crate::library::ProjectConfig {
                name: "First".into(),
                width: 200,
                height: 100,
                fps: 12,
                keyframing: false,
            })
            .unwrap();
        let s = opened(Path::new(&path));
        library.settled();
        // a minute with nothing drawn writes nothing
        assert!(tick(&s, 60).is_empty());
        // its first stroke: saved within an interval
        stroke(&s, 40.0);
        let first = tick(&s, INTERVAL_SECONDS as u32);
        assert_eq!(first.len(), 1, "{first:?}");
        let killed_then = opened(Path::new(&path));
        assert_eq!(painted(&killed_then.timeline()), 1);
        drop(killed_then);
        // more drawn, then the animation played on and on: saved within an interval and the
        // longest put-off, though it never stops
        s.add_drawing();
        stroke(&s, 60.0);
        s.play_pause();
        assert!(s.with(|st| st.editor.playing()));
        let playing = tick(&s, (INTERVAL_SECONDS + LONGEST_PUT_OFF_SECONDS) as u32 + 1);
        assert_eq!(playing.len(), 1, "{playing:?}");
        assert!(s.with(|st| st.editor.playing()));
        // the app ended now: no close, no save of its own
        std::mem::forget(s);
        std::mem::forget(library);
        let next = crate::ProjectLibrary::new(projects);
        let found = next.reopen();
        let back = opened(Path::new(&path));
        let timeline = back.timeline();
        let left: Vec<_> = std::fs::read_dir(dir.join("projects"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| !n.starts_with('.'))
            .collect();
        let _ = std::fs::remove_dir_all(&dir);
        println!("saved at {first:?} s after the first stroke, {playing:?} s into playing");
        assert_eq!(found, Some(path));
        assert_eq!(painted(&timeline), 2);
        assert!(left.iter().all(|n| !n.ends_with(".saving")), "{left:?}");
    }

    #[test]
    fn a_change_makes_a_save_due_soon_spaced_by_how_long_saves_take() {
        let mut a = Autosave::default();
        // no project file open: changes looked at make nothing due
        a.look(1.0, 7);
        assert_eq!(a.due(1.0), None);
        a.open(0.0, 7);
        assert_eq!(a.due(0.0), Some(30.0));
        // the same changes looked at again: nothing new
        a.look(2.0, 7);
        assert_eq!(a.due(2.0), Some(28.0));
        // a change seen at 3: due 5 seconds on; later ones keep the first's time
        a.look(3.0, 8);
        a.look(4.0, 9);
        assert_eq!(a.due(4.0), Some(SOON_SECONDS - 1.0));
        assert!(!a.take(7.9, false));
        assert!(a.take(8.0, false));
        // nothing changed since: the interval's
        a.took(0.2);
        a.look(9.0, 9);
        assert_eq!(a.due(9.0), Some(29.0));
        // a quick save: the next change saved 5 seconds after it is seen
        a.look(10.0, 10);
        assert_eq!(a.due(10.0), Some(5.0));
        assert!(a.take(15.0, false));
        // a slow one (3 s): saves spaced by five times as long, from the last one's start
        a.took(3.0);
        a.look(16.0, 11);
        assert_eq!(a.due(16.0), Some(15.0 + 15.0 - 16.0));
        assert!(a.take(30.0, false));
        // slower still: never later than the interval
        a.took(20.0);
        a.look(31.0, 12);
        assert_eq!(a.due(31.0), Some(29.0));
        // a busy screen puts a soon save off as it does any, for 30 seconds at most
        assert!(a.take(60.0, false));
        a.took(0.1);
        a.look(61.0, 13);
        assert!(!a.take(66.0, true));
        assert_eq!(a.due(66.0), Some(1.0));
        assert!(!a.take(95.0, true));
        assert!(a.take(96.0, true));
        // a time that isn't a number never spaces saves
        a.took(f64::NAN);
        a.look(97.0, 14);
        assert_eq!(a.due(97.0), Some(SOON_SECONDS));
        a.close();
        a.look(98.0, 15);
        assert_eq!(a.due(98.0), None);
    }

    /// A run of work through the clock, in a model of the interface (it looks every second, or
    /// sooner when a save is due, and asks for none while one runs) and of saves taking `save`
    /// seconds each (the project copied as one begins, on the disk once it ends): changes at
    /// `changes` (seconds from the opening), the screen busy over the spans `busy`, until `until`.
    /// `soon`: the clock looks at the changes (false: the interval alone, as before). The most
    /// seconds of work a kill at any moment would lose: from the oldest change not yet on the disk.
    fn most_lost(changes: &[f64], busy: &[(f64, f64)], save: f64, until: f64, soon: bool) -> f64 {
        let step = 0.01;
        let mut a = Autosave::default();
        a.open(0.0, 0);
        let mut revision = 0u64;
        let mut made = 0;
        // the save under way: when it began and ends
        let mut saving: Option<(f64, f64)> = None;
        // every change made by this time is on the disk; the oldest that may not be
        let mut kept = 0.0;
        let mut oldest = 0;
        let mut look = 1.0;
        let mut most: f64 = 0.0;
        let is_busy = |t: f64| busy.iter().any(|&(from, to)| t >= from && t < to);
        let mut i = 0u32;
        loop {
            let t = f64::from(i) * step;
            if t > until {
                break;
            }
            while changes.get(made).is_some_and(|&c| c <= t) {
                made += 1;
                revision += 1;
            }
            if let Some((began, ends)) = saving
                && t >= ends
            {
                kept = began;
                a.took(save);
                saving = None;
            }
            if t >= look {
                if soon {
                    a.look(t, revision);
                }
                let due = a.due(t).unwrap_or(1.0);
                if due <= 0.0 && saving.is_none() && a.take(t, is_busy(t)) {
                    saving = Some((t, t + save));
                }
                let due = a.due(t).unwrap_or(1.0);
                look = t + due.clamp(0.25, 1.0);
            }
            while changes.get(oldest).is_some_and(|&c| c <= kept) {
                oldest += 1;
            }
            if let Some(&c) = changes.get(oldest).filter(|&&c| c <= t) {
                most = most.max(t - c);
            }
            i += 1;
        }
        most
    }

    /// The most seconds of work a kill can lose with saves taking `save` seconds, the screen busy
    /// (`busy`) or not: a change is seen within a look, saved soon (or spaced, at most an
    /// interval), asked for within a look, put off while the screen is busy, one under way waited
    /// for, then written.
    fn bound(save: f64, busy: bool) -> f64 {
        let spaced = SOON_SECONDS.max(SAVE_SHARE * save).min(INTERVAL_SECONDS);
        let waited = if save > spaced { save } else { 0.0 };
        spaced + 2.0 * RETRY_SECONDS + if busy { LONGEST_PUT_OFF_SECONDS + RETRY_SECONDS } else { 0.0 } + waited + save
    }

    /// A crash, or the system ending the app, loses only the last few seconds of work: a change is
    /// on the disk within `bound` (5 seconds, a look, the save's own time; a busy screen's put-off
    /// on top) where the interval alone left up to half a minute and more, saves that take long
    /// (a slow device) spaced so they take a fifth of the time at most. Printed: the most lost,
    /// before (the interval alone) and now.
    #[test]
    fn a_kill_at_any_moment_loses_only_the_last_few_seconds_of_work() {
        // drawing on and on: a stroke every 2 seconds, each a second with the pen down
        let strokes: Vec<f64> = (1..240).map(|n| f64::from(n) * 2.0).collect();
        let pen_down: Vec<(f64, f64)> = strokes.iter().map(|&c| (c - 1.0, c)).collect();
        // a few strokes, then the animation played for two minutes
        let few = [3.0, 4.5, 6.0];
        let playing = [(7.0, 127.0)];
        // a stroke now and then, the screen quiet between
        let now_and_then: Vec<f64> = (0..40).map(|n| 1.3 + f64::from(n) * 11.7).collect();
        let mut rows = Vec::new();
        for save in [0.05, 0.5, 2.0, 6.0, 35.0] {
            for (name, changes, busy, until, is_busy) in [
                ("drawing", &strokes[..], &pen_down[..], 480.0, true),
                ("then playing", &few[..], &playing[..], 140.0, true),
                ("now and then", &now_and_then[..], &[][..], 480.0, false),
            ] {
                let before = most_lost(changes, busy, save, until, false);
                let now = most_lost(changes, busy, save, until, true);
                rows.push(format!("save {save:>5} s, {name:<12}: {before:>6.1} s before, {now:>6.1} s now"));
                assert!(now <= bound(save, is_busy) + 0.05, "save {save} s, {name}: {now} s");
                // never worse while saves are quick enough to come sooner than the interval (one
                // slower than it is spaced by the interval alone, as before, its times aside)
                if save * SAVE_SHARE <= INTERVAL_SECONDS {
                    assert!(now <= before + 0.05, "save {save} s, {name}: {now} s, before {before} s");
                }
                // quick saves: a quiet screen's work is on the disk within seconds
                if save <= 0.5 && !is_busy {
                    assert!(now <= SOON_SECONDS + 2.0 * RETRY_SECONDS + save + 0.05, "{name}: {now} s");
                    assert!(before >= INTERVAL_SECONDS - 1.0, "{name}: {before} s before");
                }
            }
        }
        println!("{}", rows.join("\n"));
        // drawing on and on with quick saves: a few seconds, where it was half a minute
        let drawing = most_lost(&strokes, &pen_down, 0.05, 480.0, true);
        assert!(drawing <= 10.0, "{drawing}");
    }

    /// A stroke on a project file is on the disk within seconds of it, as the clock is looked
    /// at every second, and an app killed then finds it on reopening; a few seconds without a
    /// change write nothing more.
    #[test]
    fn a_stroke_is_on_the_disk_within_seconds_and_found_after_a_kill() {
        let dir = folder("soon");
        let path = dir.join("Soon.tsproj");
        new_file(&path, 200, 100);
        let s = opened(&path);
        assert!(tick(&s, 10).is_empty());
        stroke(&s, 50.0);
        let saved = tick(&s, 40);
        println!("a stroke saved {saved:?} s after it");
        assert_eq!(saved.len(), 1, "{saved:?}");
        assert!(saved[0] as f64 <= SOON_SECONDS + 2.0 * RETRY_SECONDS, "{saved:?}");
        // the app killed now
        std::mem::forget(s);
        let back = opened(&path);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(painted(&back.timeline()), 1);
    }
}
