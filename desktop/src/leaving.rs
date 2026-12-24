//! Leaving the open project, for the projects screen or as the window closes: it is saved on a
//! thread of its own, so that the window goes on being drawn and answers the system however long
//! the save takes. The window takes no input meanwhile (nothing done after the save began could be
//! kept), says that it is saving once that has gone on for a while, and a window closed meanwhile
//! waits for it. A project that couldn't be saved stays open, its alert the way out.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use egui::{Align2, Color32, Event, FontId, Rect, Ui, pos2, vec2};
use tooncraft_core::{LEAVE_UNSAVED, SaveTrouble, Session, chrome};

use crate::ui::{UiState, c, theme};

/// Where leaving the project goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Projects,
    /// The app closes.
    Close,
}

/// The project being left, if it is.
#[derive(Debug, Default)]
pub struct Leaving(Option<Under>);

#[derive(Debug)]
struct Under {
    to: To,
    since: Instant,
    saved: Receiver<bool>,
}

impl Leaving {
    /// Starts leaving for `to`: `save` (whether it saved) run on a thread of its own, `wake` after
    /// it. Under way already: only closing the app is taken in, for once that save is over.
    pub fn start(
        &mut self,
        to: To,
        save: impl FnOnce() -> bool + Send + 'static,
        wake: impl FnOnce() + Send + 'static,
    ) {
        if let Some(under) = &mut self.0 {
            if to == To::Close {
                under.to = To::Close;
            }
            return;
        }
        let (tell, saved) = channel();
        self.0 = Some(Under { to, since: Instant::now(), saved });
        // (with no thread to be had, `over` finds nobody left to tell it: not saved)
        let started = std::thread::Builder::new().name("leave".into()).spawn(move || {
            // told, and the window woken, however the save ends
            let _woken = OnDrop(Some(wake));
            let tell = tell;
            let _ = tell.send(save());
        });
        if let Err(e) = started {
            log::error!("no thread to save on: {e}");
        }
    }

    /// Since when the project is being left.
    pub fn since(&self) -> Option<Instant> {
        self.0.as_ref().map(|u| u.since)
    }

    /// Once the save is over: where to go, and whether it saved.
    pub fn over(&mut self) -> Option<(To, bool)> {
        let under = self.0.as_ref()?;
        let saved = match under.saved.try_recv() {
            Ok(saved) => saved,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => false,
        };
        let to = under.to;
        self.0 = None;
        Some((to, saved))
    }
}

/// Runs what it holds as it goes, a panic's unwinding included.
struct OnDrop<F: FnOnce()>(Option<F>);

impl<F: FnOnce()> Drop for OnDrop<F> {
    fn drop(&mut self) {
        if let Some(f) = self.0.take() {
            f();
        }
    }
}

/// The save of a leave for `to` failed: the alert offering to leave without saving, in place of one
/// that doesn't. There is always a way out, even of a save that died without a word.
pub fn failed(state: &mut UiState, session: &Session, to: To) {
    let mut trouble = session.save_trouble().or(state.save_trouble.take()).unwrap_or_else(|| SaveTrouble {
        title: "The Project Couldn't Be Saved".to_owned(),
        message: "Your changes stay open here.".to_owned(),
        leave: None,
    });
    trouble.leave.get_or_insert_with(|| LEAVE_UNSAVED.to_owned());
    state.save_trouble = Some(trouble);
    state.closing = to == To::Close;
}

/// A frame's input while the project is left: only what lets go of what is held.
pub fn only_letting_go(raw: &mut egui::RawInput) {
    raw.events.retain(|e| match e {
        Event::PointerButton { pressed, .. } | Event::Key { pressed, .. } => !pressed,
        Event::Touch { phase, .. } => matches!(phase, egui::TouchPhase::End | egui::TouchPhase::Cancel),
        Event::PointerGone | Event::WindowFocused(_) => true,
        _ => false,
    });
    raw.dropped_files.clear();
    raw.hovered_files.clear();
}

/// How often the notice looks how far the save is.
const LOOK: Duration = Duration::from_millis(200);

/// The notice that the project is being saved, and how far that is (`text`: the core's words), where
/// the canvas's notices show, once it has been for as long as the core says.
pub fn notice(ui: &Ui, canvas: Rect, since: Instant, text: &str) {
    let after = Duration::from_millis(tooncraft_core::autosave::leaving_notice().after_ms);
    let gone = since.elapsed();
    if gone < after {
        ui.ctx().request_repaint_after(after.saturating_sub(gone));
        return;
    }
    ui.ctx().request_repaint_after(LOOK);
    let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("leaving")));
    let font = FontId::proportional(chrome::NOTICE_TEXT);
    let words = p.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE).size().x;
    let r = Rect::from_center_size(
        pos2(canvas.center().x, canvas.top() + chrome::NOTICE_Y),
        vec2(words + 2.0 * chrome::NOTICE_PADDING, chrome::NOTICE_HEIGHT),
    );
    p.rect_filled(r, chrome::NOTICE_RADIUS, c(theme().background0));
    p.text(r.center(), Align2::CENTER_CENTER, text, font, c(theme().foreground));
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tooncraft_engine::project::Project;
    use tooncraft_engine::projfile::{self, EditState};

    use super::*;

    /// `over`, waited for.
    fn over(l: &mut Leaving) -> (To, bool) {
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(o) = l.over() {
                return o;
            }
            assert!(Instant::now() < until, "never over");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn a_save_that_takes_long_never_holds_the_window_up_and_closing_waits_for_it() {
        let (go, wait) = channel::<()>();
        let (woke, woken) = channel::<()>();
        let mut l = Leaving::default();
        let asked = Instant::now();
        l.start(To::Projects, move || wait.recv().is_ok(), move || woke.send(()).unwrap());
        assert!(asked.elapsed() < Duration::from_secs(5));
        // frames go by, and the window is closed: nothing is over until the save is
        for _ in 0..5 {
            assert!(l.since().is_some() && l.over().is_none());
        }
        l.start(To::Close, || panic!("a second save"), || panic!("a second save"));
        // Projects asked for again doesn't call the closing off
        l.start(To::Projects, || panic!("a second save"), || panic!("a second save"));
        assert!(l.over().is_none());
        go.send(()).unwrap();
        woken.recv_timeout(Duration::from_secs(30)).unwrap();
        assert_eq!(over(&mut l), (To::Close, true));
        assert!(l.since().is_none() && l.over().is_none());
    }

    #[test]
    fn a_save_that_dies_is_over_and_not_saved() {
        let (woke, woken) = channel::<()>();
        let mut l = Leaving::default();
        l.start(To::Close, || panic!("the save died"), move || woke.send(()).unwrap());
        woken.recv_timeout(Duration::from_secs(30)).unwrap();
        // (told by the time the window is woken)
        assert_eq!(l.over(), Some((To::Close, false)));
        let mut state = UiState::default();
        failed(&mut state, &Session::new(), To::Close);
        assert!(state.closing && state.save_trouble.is_some_and(|t| t.leave.is_some()));
    }

    #[test]
    fn while_leaving_only_what_lets_go_reaches_the_editor() {
        let press = |pressed| Event::PointerButton {
            pos: pos2(1.0, 1.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut raw = egui::RawInput {
            events: vec![press(true), Event::PointerMoved(pos2(2.0, 2.0)), Event::Text("a".into()), press(false)],
            ..Default::default()
        };
        only_letting_go(&mut raw);
        assert_eq!(raw.events, [press(false)]);
    }

    /// The window closed with a project that can't be saved: the app used to end, the work lost with
    /// a line in the log. It stays, tells why, and closes only by the alert's own button.
    #[test]
    fn closing_with_a_project_that_cant_be_saved_stays_and_offers_to_leave_without_saving() {
        let dir = std::env::temp_dir().join(format!("tooncraft-close-unsaved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Kept.tsproj");
        std::fs::write(&path, projfile::write(&Project::new("Kept", 64, 64, 24), &EditState::default(), 0).unwrap())
            .unwrap();
        let session = Session::new();
        session.open_project(path.to_string_lossy().into_owned()).unwrap();
        session.add_drawing_layer();
        // no folder to save in: a file in its place (one only gone is made again by the save)
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::write(&dir, b"").unwrap();

        let ctx = egui::Context::default();
        crate::ui::prepare(&ctx);
        let mut state = UiState::default();
        let mut time = 0.0;
        let mut frame = |state: &mut UiState, events: Vec<Event>| {
            time += 0.1;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1440.0, 900.0))),
                time: Some(time),
                events,
                ..Default::default()
            };
            ctx.run_ui(raw, |ui| crate::ui::editor(ui, &session, state)).textures_delta.clear();
        };
        // the clock's save failed just before: its alert (OK alone) is up as the window is closed
        assert!(session.save().is_err());
        frame(&mut state, Vec::new());
        assert_eq!(state.save_trouble.as_ref().map(|t| t.leave.is_some()), Some(false));

        let mut l = Leaving::default();
        let s: Arc<Session> = Arc::clone(&session);
        l.start(To::Close, move || s.close_project().is_ok(), || ());
        assert_eq!(over(&mut l), (To::Close, false));
        failed(&mut state, &session, To::Close);
        let trouble = state.save_trouble.clone().unwrap();
        assert!(trouble.leave.is_some());
        assert!(session.project_path().is_some(), "still open");
        frame(&mut state, Vec::new());
        assert!(!state.close_now && state.save_trouble.is_some());

        // the alert's last button, found by where a tap answers it
        let press = |pos, pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut y = 890.0;
        while state.save_trouble.is_some() && y > 0.0 {
            let at = pos2(720.0, y);
            for e in [Event::PointerMoved(at), press(at, true), press(at, false)] {
                frame(&mut state, vec![e]);
            }
            y -= 12.0;
        }
        assert!(state.close_now, "Leave Without Saving closes the app");
        assert!(!state.to_projects && !state.closing);
        assert_eq!(session.project_path(), None);
        let _ = std::fs::remove_file(&dir);
    }
}
