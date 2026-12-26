//! The pen's side button, standing in for a double tap on the pen: as Settings' Pen Button says,
//! the eraser taken up (and, with the eraser in hand, the tool used before it), the tool used before
//! taken up, the colour picker shown, or nothing. The tool used before is the one in hand before the
//! last change of tool.

use super::{Editor, Tool};

/// What the pen's button does (Settings › Gestures › Pen Button), in the setting's order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum PenButtonAction {
    /// The eraser, and with it in hand the tool used before (the first choice, as a pen's own).
    #[default]
    EraserAndBack,
    /// The tool used before.
    ToolBefore,
    /// The colour picker shown.
    ColourPicker,
    /// Nothing.
    Nothing,
}

impl PenButtonAction {
    /// The choice at place `index` of the setting's list (the first for any other).
    pub fn from_index(index: usize) -> PenButtonAction {
        match index {
            1 => PenButtonAction::ToolBefore,
            2 => PenButtonAction::ColourPicker,
            3 => PenButtonAction::Nothing,
            _ => PenButtonAction::EraserAndBack,
        }
    }
}

/// What a press of the pen's button asks of the interface after the core did its part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PenButtonOutcome {
    /// Nothing changed.
    Nothing,
    /// Another tool is in hand (the bars show it).
    ToolChanged,
    /// The interface shows the colour picker (as its button does).
    ShowColourPicker,
}

/// How the system tells of a pen's side buttons: as the buttons its pointer's events show held
/// (hovering or touching; their own press and release events among them), or as keys its device
/// sends for them (some pens, some systems).
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PenButtonSource {
    Pointer,
    Key,
}

impl Editor {
    /// The pen's buttons, as `source` tells now, held (any of them) or not: a press when none was
    /// held, as either source told, and one is now, which does what Settings' Pen Button says (see
    /// [`Editor::press_pen_button`]); else nothing. So a press is one press however many ways the
    /// system tells of it (its press event, the buttons its next events show held, a key), and is
    /// heard even where one of them doesn't come (a press while the pen touches, a pen whose
    /// system never sends the press event). A key pressed again while it shows held (its release
    /// was lost) is a new press.
    pub fn pen_buttons(&mut self, source: PenButtonSource, held: bool) -> PenButtonOutcome {
        let (pointer, key) = self.pen_buttons_held;
        let was = pointer || key;
        let again = source == PenButtonSource::Key && held && key && !pointer;
        self.pen_buttons_held = match source {
            PenButtonSource::Pointer => (held, key),
            PenButtonSource::Key => (pointer, held),
        };
        if held && (!was || again) { self.press_pen_button() } else { PenButtonOutcome::Nothing }
    }

    /// Settings' Pen Button.
    pub fn set_pen_button(&mut self, action: PenButtonAction) {
        self.pen_button = action;
    }

    pub fn pen_button_action(&self) -> PenButtonAction {
        self.pen_button
    }

    /// The tool in hand before the last change of tool.
    pub fn tool_before(&self) -> Tool {
        self.tool_before
    }

    /// The pen's button pressed (hovering or touching): what Settings' Pen Button says.
    pub fn press_pen_button(&mut self) -> PenButtonOutcome {
        let to = match self.pen_button {
            PenButtonAction::EraserAndBack if self.tool != Tool::Eraser => Tool::Eraser,
            PenButtonAction::EraserAndBack | PenButtonAction::ToolBefore => self.tool_before,
            PenButtonAction::ColourPicker => return PenButtonOutcome::ShowColourPicker,
            PenButtonAction::Nothing => return PenButtonOutcome::Nothing,
        };
        if to == self.tool {
            return PenButtonOutcome::Nothing;
        }
        self.take_tool(to, false);
        PenButtonOutcome::ToolChanged
    }
}

#[cfg(test)]
mod tests {
    use tooncraft_engine::project::Project;

    use super::*;

    #[test]
    fn the_pen_button_does_what_the_setting_says() {
        let mut e = Editor::new(Project::new("t", 200, 100, 24));
        assert_eq!(e.tool(), Tool::Brush);
        // the first choice: the eraser, then back to the tool before it, again and again
        assert_eq!(e.pen_button_action(), PenButtonAction::EraserAndBack);
        assert_eq!(e.press_pen_button(), PenButtonOutcome::ToolChanged);
        assert_eq!((e.tool(), e.tool_before()), (Tool::Eraser, Tool::Brush));
        assert_eq!(e.press_pen_button(), PenButtonOutcome::ToolChanged);
        assert_eq!(e.tool(), Tool::Brush);
        // from the fill tool: the eraser and back to the fill
        e.pick_tool(Tool::Fill);
        e.press_pen_button();
        assert_eq!(e.tool(), Tool::Eraser);
        e.press_pen_button();
        assert_eq!(e.tool(), Tool::Fill);
        // the tool before: to and fro between the last two
        e.set_pen_button(PenButtonAction::from_index(1));
        assert_eq!(e.press_pen_button(), PenButtonOutcome::ToolChanged);
        assert_eq!(e.tool(), Tool::Eraser);
        e.press_pen_button();
        assert_eq!(e.tool(), Tool::Fill);
        e.pick_tool(Tool::Smudge);
        e.press_pen_button();
        assert_eq!(e.tool(), Tool::Fill);
        // the colour picker: the interface shows it, the tool stays
        e.set_pen_button(PenButtonAction::from_index(2));
        assert_eq!(e.press_pen_button(), PenButtonOutcome::ShowColourPicker);
        assert_eq!(e.tool(), Tool::Fill);
        // nothing
        e.set_pen_button(PenButtonAction::from_index(3));
        assert_eq!(e.press_pen_button(), PenButtonOutcome::Nothing);
        assert_eq!(e.tool(), Tool::Fill);
        // a list place past the end: the first choice
        assert_eq!(PenButtonAction::from_index(9), PenButtonAction::EraserAndBack);
    }

    /// GitHub #92 (a Galaxy tablet's S Pen button did nothing): a press is heard from whatever the
    /// system tells of it, the buttons a pen's events show held as much as its press event or a
    /// key, and is one press however many of those tell of it.
    #[test]
    fn a_pen_button_press_is_heard_once_from_whatever_tells_of_it() {
        use PenButtonSource::{Key, Pointer};
        let mut e = Editor::new(Project::new("t", 200, 100, 24));
        // the buttons held in the pen's events (no press event came): pressed once, held on
        assert_eq!(e.pen_buttons(Pointer, false), PenButtonOutcome::Nothing);
        assert_eq!(e.pen_buttons(Pointer, true), PenButtonOutcome::ToolChanged);
        assert_eq!(e.tool(), Tool::Eraser);
        for _ in 0..3 {
            assert_eq!(e.pen_buttons(Pointer, true), PenButtonOutcome::Nothing);
        }
        assert_eq!(e.tool(), Tool::Eraser);
        // let go and pressed again: back to the brush
        assert_eq!(e.pen_buttons(Pointer, false), PenButtonOutcome::Nothing);
        assert_eq!(e.pen_buttons(Pointer, true), PenButtonOutcome::ToolChanged);
        assert_eq!(e.tool(), Tool::Brush);
        assert_eq!(e.pen_buttons(Pointer, false), PenButtonOutcome::Nothing);
        // told as a key and in the pen's events both, either first: one press
        assert_eq!(e.pen_buttons(Key, true), PenButtonOutcome::ToolChanged);
        assert_eq!(e.pen_buttons(Pointer, true), PenButtonOutcome::Nothing);
        assert_eq!(e.pen_buttons(Key, false), PenButtonOutcome::Nothing);
        assert_eq!(e.pen_buttons(Pointer, false), PenButtonOutcome::Nothing);
        assert_eq!(e.tool(), Tool::Eraser);
        assert_eq!(e.pen_buttons(Pointer, true), PenButtonOutcome::ToolChanged);
        assert_eq!(e.pen_buttons(Key, true), PenButtonOutcome::Nothing);
        assert_eq!(e.pen_buttons(Pointer, false), PenButtonOutcome::Nothing);
        assert_eq!(e.pen_buttons(Key, false), PenButtonOutcome::Nothing);
        assert_eq!(e.tool(), Tool::Brush);
        // a key whose release was lost: pressed again, a press
        assert_eq!(e.pen_buttons(Key, true), PenButtonOutcome::ToolChanged);
        assert_eq!(e.pen_buttons(Key, true), PenButtonOutcome::ToolChanged);
        assert_eq!(e.tool(), Tool::Brush);
        // the setting still rules: nothing set, nothing done
        e.set_pen_button(PenButtonAction::Nothing);
        assert_eq!(e.pen_buttons(Key, false), PenButtonOutcome::Nothing);
        assert_eq!(e.pen_buttons(Pointer, true), PenButtonOutcome::Nothing);
        assert_eq!(e.tool(), Tool::Brush);
    }

    #[test]
    fn the_eraser_and_back_with_no_tool_before_leaves_the_eraser_in_hand() {
        let mut e = Editor::new(Project::new("t", 200, 100, 24));
        e.pick_tool(Tool::Eraser);
        // the tool before the eraser: the brush
        assert_eq!(e.tool_before(), Tool::Brush);
        assert_eq!(e.press_pen_button(), PenButtonOutcome::ToolChanged);
        assert_eq!(e.tool(), Tool::Brush);
        // with the tool before the same as the tool in hand: nothing changes
        let mut e = Editor::new(Project::new("t", 200, 100, 24));
        e.set_pen_button(PenButtonAction::ToolBefore);
        assert_eq!(e.press_pen_button(), PenButtonOutcome::Nothing);
    }
}
