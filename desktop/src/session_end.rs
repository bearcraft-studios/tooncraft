//! Windows shutting down, restarting or logging off with a project open: the window is asked first,
//! and the app ended soon after it agrees. The project is saved before it does, Windows showing why
//! it waits meanwhile; one that can't be saved holds the shutdown up, which Windows lets the user
//! call off or go through with. (Elsewhere the app is told as its event loop ends.)

use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tooncraft_core::Session;

/// The session whose project is saved.
static OPEN: Mutex<Option<Arc<Session>>> = Mutex::new(None);

/// How long a save is waited for before the shutdown is held up instead.
#[cfg_attr(not(windows), allow(dead_code))]
const LONGEST: Duration = Duration::from_secs(60);

pub fn watch(session: &Arc<Session>) {
    if let Ok(mut open) = OPEN.lock() {
        *open = Some(Arc::clone(session));
    }
}

/// `session`'s project saved, `longest` waited for at most: whether it is. On a thread of its own:
/// the message can come while this one is in the middle of something.
#[cfg_attr(not(windows), allow(dead_code))]
fn saved(session: Arc<Session>, longest: Duration) -> bool {
    let (tell, told) = channel();
    let started = std::thread::Builder::new().name("last save".into()).spawn(move || {
        let saved = session.save();
        if let Err(e) = &saved {
            log::error!("saving the project as Windows shuts down: {e}");
        }
        let _ = tell.send(saved.is_ok());
    });
    if let Err(e) = started {
        log::error!("no thread to save on: {e}");
        return false;
    }
    told.recv_timeout(longest).unwrap_or(false)
}

#[cfg(windows)]
pub use windows_messages::message;

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows_messages {
    use windows::Win32::Foundation::{HWND, LRESULT, WPARAM};
    use windows::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
    use windows::Win32::UI::WindowsAndMessaging::{WM_ENDSESSION, WM_QUERYENDSESSION};
    use windows::core::{PCWSTR, w};

    use super::{LONGEST, OPEN, saved};

    /// What Windows shows beside the app while it waits for it.
    fn say(hwnd: HWND, why: PCWSTR) {
        // SAFETY: the window is this thread's own, the words a constant (a window that is gone is
        // refused)
        let _ = unsafe { ShutdownBlockReasonCreate(hwnd, why) };
    }

    fn say_nothing(hwnd: HWND) {
        // SAFETY: as above
        let _ = unsafe { ShutdownBlockReasonDestroy(hwnd) };
    }

    /// The window's messages of a shutdown, answered; none for any other.
    pub fn message(hwnd: HWND, msg: u32, wparam: WPARAM) -> Option<LRESULT> {
        if msg != WM_QUERYENDSESSION && msg != WM_ENDSESSION {
            return None;
        }
        let session = OPEN.lock().ok().and_then(|s| s.clone());
        if msg == WM_QUERYENDSESSION {
            say(hwnd, w!("Your project is being saved."));
            if session.is_none_or(|s| saved(s, LONGEST)) {
                return Some(LRESULT(1));
            }
            say(hwnd, w!("Your project couldn't be saved."));
            return Some(LRESULT(0));
        }
        // the shutdown goes ahead (the app may end as this returns), or was called off
        if wparam.0 != 0 {
            if let Some(session) = session {
                saved(session, LONGEST);
            }
            crate::copy_out::end_all(crate::copy_out::LONGEST);
            tooncraft_core::applog::log_app_closed();
        }
        say_nothing(hwnd);
        Some(LRESULT(0))
    }

    #[cfg(test)]
    mod tests {
        use tooncraft_core::Session;
        use tooncraft_engine::project::Project;
        use tooncraft_engine::projfile::{self, EditState};
        use windows::Win32::UI::WindowsAndMessaging::WM_CLOSE;

        use super::*;

        #[test]
        fn windows_shutting_down_waits_for_the_save_and_is_held_up_when_it_fails() {
            let dir = std::env::temp_dir().join(format!("tooncraft-shutdown-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("Open.tsproj");
            std::fs::write(
                &path,
                projfile::write(&Project::new("Open", 64, 64, 24), &EditState::default(), 0).unwrap(),
            )
            .unwrap();
            let session = Session::new();
            session.open_project(path.to_string_lossy().into_owned()).unwrap();
            super::super::watch(&session);
            let none = HWND::default();
            assert_eq!(message(none, WM_CLOSE, WPARAM(0)), None);
            let layers = || {
                let p = projfile::read(&std::fs::read(&path).unwrap()).unwrap().project;
                p.scenes[0].layers[0].drawings[0].layers.len()
            };
            let before = layers();
            session.add_drawing_layer();
            assert_eq!(message(none, WM_QUERYENDSESSION, WPARAM(0)), Some(LRESULT(1)));
            assert_eq!(layers(), before + 1);
            // called off by another app: the project is still open and saves
            assert_eq!(message(none, WM_ENDSESSION, WPARAM(0)), Some(LRESULT(0)));
            assert!(session.project_path().is_some());
            session.add_drawing_layer();
            // no folder to save in: a file in its place (one only gone is made again by the save)
            std::fs::remove_dir_all(&dir).unwrap();
            std::fs::write(&dir, b"").unwrap();
            assert_eq!(message(none, WM_QUERYENDSESSION, WPARAM(0)), Some(LRESULT(0)));
            // room again
            std::fs::remove_file(&dir).unwrap();
            std::fs::create_dir_all(&dir).unwrap();
            assert_eq!(message(none, WM_QUERYENDSESSION, WPARAM(0)), Some(LRESULT(1)));
            assert_eq!(layers(), before + 2);
            let _ = std::fs::remove_dir_all(&dir);
            *OPEN.lock().unwrap() = None;
        }
    }
}
