//! A plugin's message at work on the project while the person is too.

use std::sync::mpsc::channel;

use tooncraft_engine::geom::Vec2;

use super::*;
use crate::Session;

const BY: PluginRef<'static> = PluginRef { id: "jane.bake", name: "Bake" };

fn app_on(session: &Session) -> Arc<ToonApp> {
    let app = ToonApp::new(Weak::new());
    app.take_session(&session.shared);
    app
}

/// The plugin paints pixel `x` of `layer`'s top row red: whether it could.
fn paint(app: &ToonApp, step: &mut Step, layer: u64, x: i32) -> bool {
    app.write_pixels(BY, step, layer, Area { x, y: 0, w: 1, h: 1 }, &[255, 0, 0, 255])
}

/// Whether that pixel is red.
fn red(app: &ToonApp, layer: u64, x: i32) -> bool {
    app.read_pixels(layer, Area { x, y: 0, w: 1, h: 1 }).unwrap()[..2] == [255, 0]
}

/// A press during a long message (a bake) is the person's to finish: the message's next change
/// waits for the pen, not only its first, and the stroke is a step of its own.
#[test]
fn every_change_of_a_message_waits_for_the_pen() {
    let session = Session::with_canvas(256, 256, 24);
    session.set_viewport(640.0, 480.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    session.add_drawing();
    // where the canvas's `x`, `y` shows
    let on_screen = |st: &crate::State, x, y| st.editor.view().to_screen().apply(Vec2::new(x, y));
    let layer = session.shared.state.lock().editor.drawing_layers()[0].id;
    let steps = || session.shared.state.lock().editor.undo_steps();
    let before = steps();
    let app = app_on(&session);
    let ((said, heard), (go, on)) = (channel(), channel());
    let plugin = std::thread::spawn({
        let app = Arc::clone(&app);
        move || {
            let mut step = Step::default();
            assert!(paint(&app, &mut step, layer, 0));
            said.send(()).unwrap();
            on.recv().unwrap();
            assert!(paint(&app, &mut step, layer, 1));
            app.end_step(BY, &mut step);
            step.waited
        }
    });
    heard.recv().unwrap();
    {
        let mut st = session.shared.state.lock();
        st.editor.pick_tool(crate::editor::Tool::Brush);
        let at = on_screen(&st, 150.0, 150.0);
        assert!(st.editor.stroke_begin(at, 0.5));
    }
    go.send(()).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    {
        let mut st = session.shared.state.lock();
        assert!(st.editor.stroking(), "the stroke goes on");
        let at = on_screen(&st, 200.0, 190.0);
        st.editor.stroke_to(at, 0.5);
        st.editor.stroke_end();
    }
    assert!(plugin.join().unwrap() >= Duration::from_millis(150), "the wait isn't counted against its time");
    assert_eq!(steps(), before + 3);
    let strokes = |app: &ToonApp| {
        app.read_pixels(layer, Area { x: 140, y: 140, w: 70, h: 60 })
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] > 0)
    };
    let now = || (red(&app, layer, 0), strokes(&app), red(&app, layer, 1));
    assert_eq!(now(), (true, true, true));
    assert!(session.undo());
    assert_eq!(now(), (true, true, false));
    assert!(session.undo());
    assert_eq!(now(), (true, false, false));
    assert!(session.undo());
    assert_eq!(now(), (false, false, false));
}

/// A project opened while a message is under way takes none of its changes, whose ids are the
/// other's; the next message works on it.
#[test]
fn a_messages_later_changes_never_land_in_a_project_opened_meanwhile() {
    let session = Session::with_canvas(64, 48, 24);
    session.add_drawing();
    let app = app_on(&session);
    let layer = |s: &Session| s.shared.state.lock().editor.drawing_layers()[0].id;
    let mut step = Step::default();
    assert!(app.call(BY, &mut step, "document.info", &Value::Null).is_ok());
    let file = session.project_file().unwrap();
    session.open_project_file(file.clone()).unwrap();
    let there = layer(&session);
    // (it had only looked at the one left)
    assert!(!paint(&app, &mut step, there, 0));
    app.end_step(BY, &mut step);
    assert!(paint(&app, &mut step, there, 1));
    session.open_project_file(file).unwrap();
    let there = layer(&session);
    assert!(!paint(&app, &mut step, there, 2));
    assert!(app.call(BY, &mut step, "layers.list", &Value::Null).is_err());
    app.end_step(BY, &mut step);
    assert_eq!([0, 1, 2].map(|x| red(&app, there, x)), [false; 3]);
    assert!(!session.undo(), "nor a step");
}
