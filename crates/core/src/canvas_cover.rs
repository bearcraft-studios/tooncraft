//! What covers the canvas until its window has shown a frame of its own (Android). A window shows
//! black until its first frame is presented, and that frame waits on the GPU's start (a device,
//! the renderer's pipelines, the project's pictures sent): seconds on a slow tablet, the canvas
//! black meanwhile as a project opened or was made. The interface draws the cover over it instead:
//! the surround and the page as the first frame lays them, the drawings coming with that frame.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::editor::Editor;

/// The surround and the page as the canvas's first frame lays them (colours `0xRRGGBB`).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CanvasCover {
    /// Round the page.
    pub surround: u32,
    /// The paper's colour on the page, if the paper shows (a clear canvas shows the surround).
    pub paper: Option<u32>,
    /// The paper fills everything, not only the page.
    pub paper_everywhere: bool,
    /// The page's four corners on the screen (pixels, as the view map puts them): top left, top
    /// right, bottom right, bottom left, each x then y.
    pub page: Vec<f32>,
}

impl CanvasCover {
    /// The cover for what `editor` shows now.
    pub(crate) fn of(editor: &Editor) -> CanvasCover {
        let (w, h) = editor.canvas_size();
        let m = editor.shown_view();
        let (w, h) = (w as f32, h as f32);
        let page = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]
            .into_iter()
            .flat_map(|(x, y)| [m.a * x + m.c * y + m.e, m.b * x + m.d * y + m.f])
            .collect();
        let clip = editor.clip();
        let paper = clip.filter(|c| editor.paper_shown(c)).map(|c| c.paper_colour_at(editor.frame()).rgb_hex());
        CanvasCover {
            surround: editor.surround(),
            paper,
            paper_everywhere: paper.is_some() && clip.is_some_and(|c| c.background_infinite),
            page,
        }
    }
}

/// The latest render turn (see `render_turns`) whose thread has shown a frame in its window; 0
/// while none has.
#[derive(Debug, Default)]
pub(crate) struct ShownTurn(AtomicU64);

impl ShownTurn {
    /// The render thread of `turn` has shown a frame in its window. A thread of an older turn
    /// finishing a frame as its window goes says nothing of the window after it.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn shown(&self, turn: u64) {
        self.0.fetch_max(turn, Ordering::AcqRel);
    }

    /// Whether the window of the render turn `current` (the session's: it moves on as a window is
    /// attached and as it is let go of) has shown a frame of its own.
    pub(crate) fn is_shown(&self, current: u64) -> bool {
        current != 0 && self.0.load(Ordering::Acquire) == current
    }
}

#[cfg(test)]
mod tests {
    use crate::Session;

    /// The cover over a canvas, as the interface asks each frame from the moment the editor shows:
    /// on it until the render thread of the window attached shows a frame, through a window let go
    /// of and another attached (the app sent away and back, a project opened again), and never
    /// lifted by a frame of a window already gone. Whatever shows is the cover or a frame drawn
    /// into the window: never the empty window, black.
    #[test]
    fn the_canvas_is_covered_until_its_own_window_shows_a_frame() {
        let s = Session::new();
        let shown = |s: &Session| s.canvas_cover().is_none();
        // the editor shows before its window is made
        assert!(!shown(&s), "covered before any window");
        // a window attached (turn 1): covered until its thread shows a frame
        let first = s.with(|st| {
            st.render_turn += 1;
            st.render_turn
        });
        assert!(!shown(&s), "covered while the first frame is made");
        s.shared.shown_turn.shown(first);
        assert!(shown(&s), "the window's own frame shows");
        // let go of (the app sent away), then another attached
        s.with(|st| st.render_turn += 1);
        assert!(!shown(&s), "covered without a window");
        let second = s.with(|st| {
            st.render_turn += 1;
            st.render_turn
        });
        assert!(!shown(&s), "covered on the new window");
        // the old thread finishing a frame as its window went: the new window is still empty
        s.shared.shown_turn.shown(first);
        assert!(!shown(&s), "a frame of the window let go of lifts no cover");
        s.shared.shown_turn.shown(second);
        assert!(shown(&s), "the new window's own frame shows");
        // and an old thread saying so after it doesn't bring the cover back over a shown canvas
        s.shared.shown_turn.shown(first);
        assert!(shown(&s), "the cover stays off once the window has shown a frame");
    }

    /// The cover lays the surround and the page where the first frame does: the page's corners by
    /// the view, in the paper's colour (none for a clear canvas, everywhere for an infinite paper).
    #[test]
    fn the_cover_lays_the_page_where_the_first_frame_does() {
        let s = Session::new();
        s.set_viewport(1000.0, 800.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        let cover = s.canvas_cover().unwrap();
        let m = s.view_map();
        let (w, h) = s.with(|st| st.editor.canvas_size());
        let (w, h) = (w as f32, h as f32);
        let at = |x: f32, y: f32| [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]];
        let corners: Vec<f32> = [at(0.0, 0.0), at(w, 0.0), at(w, h), at(0.0, h)].concat();
        assert_eq!(cover.page, corners);
        // the page fitted in the view, inside the screen
        assert!(cover.page.chunks(2).all(|p| (0.0..=1000.0).contains(&p[0]) && (0.0..=800.0).contains(&p[1])));
        assert_eq!(cover.surround, s.with(|st| st.editor.surround()));
        let paper = s.with(|st| {
            let e = &st.editor;
            e.clip().filter(|c| e.paper_shown(c)).map(|c| c.paper_colour_at(e.frame()).rgb_hex())
        });
        assert_eq!(cover.paper, paper);
        assert!(cover.paper.is_some(), "a new project's paper shows");
        assert!(!cover.paper_everywhere);
    }
}
