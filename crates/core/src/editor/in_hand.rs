//! What is in hand and not yet in the project: a press under way, a cell's grip dragged, selected
//! pixels moved and not dropped yet, a Liquify session. Every way out of where it belongs (another
//! drawing, scene or clip, playback, an export, leaving) goes through [`Editor::finish_in_hand`]
//! or [`Editor::finish_all`] first, and a save on the way through [`Editor::project_to_keep`].

use tooncraft_engine::lift::Lift;
use tooncraft_engine::project::Project;

use super::Editor;

impl Editor {
    /// Ends what is in hand, each as an undo step of its own: a press or a grip's drag as if let
    /// go, moved pixels dropped where they show. Called while what they belong to is still open.
    pub(super) fn finish_in_hand(&mut self) {
        self.end_stroke();
        self.drop_lift();
    }

    /// As [`Editor::finish_in_hand`], a Liquify session ended too: the project is about to be left
    /// or exported.
    pub(crate) fn finish_all(&mut self) {
        self.finish_in_hand();
        self.liquify_finish();
    }

    /// The project as a save on the way keeps it: with moved pixels dropped where they show and a
    /// Liquify session's layer as it shows, while in the editor both stay in hand. An app ended
    /// after it (in the background, say) has lost neither.
    pub(crate) fn project_to_keep(&mut self) -> Project {
        let lift = self.sel.lift.as_ref().filter(|l| Lift::moved(l)).cloned();
        let liquified = self.liquify_moves();
        if lift.is_none() && !liquified {
            return self.project.clone();
        }
        let held = self.project.clone();
        if let Some(lift) = &lift {
            self.land_lift(lift);
        }
        if liquified {
            self.land_liquify();
        }
        std::mem::replace(&mut self.project, held)
    }
}
