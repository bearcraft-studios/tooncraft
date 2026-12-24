//! What the editor shows open, told to the log each frame (the core tells what changed: see
//! `Session::interface_shown`), and Escape pressed: a log someone shares then says what they were
//! doing when it went wrong.

use egui::Ui;
use tooncraft_core::Session;

use crate::ui::UiState;

/// Tells the log what the editor shows open this frame (`brush_editor`: the brush editor takes the
/// screen), and Escape if it was pressed.
pub fn tell(ui: &Ui, session: &Session, state: &UiState, brush_editor: bool) {
    session.interface_shown(shown(state, brush_editor));
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        session.note_back("Escape".to_owned());
    }
}

/// What the editor shows open, by name: the brush editor or the Export page over everything, the
/// popover, the panels and the pages pushed in them, the menus, the Help card's page and the
/// alerts.
pub fn shown(state: &UiState, brush_editor: bool) -> Vec<String> {
    let mut open: Vec<String> = Vec::new();
    if brush_editor {
        open.push("brush editor".to_owned());
    }
    if state.export.open {
        open.push("export page".to_owned());
    }
    if let Some(p) = state.popover {
        open.push(format!("{p:?}"));
    }
    let flags = [
        (state.fullscreen, "full screen"),
        (state.layers_open, "layers panel"),
        (state.properties_open, "properties panel"),
        (state.effects_page, "add effect page"),
        (state.blend_page, "blend mode page"),
        (state.loop_page, "loop mode page"),
        (state.typeface_page, "typeface page"),
        (state.choice_page.is_some(), "choice page"),
        (state.bone_hierarchy_page, "bone hierarchy page"),
        (state.bone_bindings_page, "bone bindings page"),
        (state.symbol_loop_page, "symbol loop mode page"),
        (state.clip_page, "clip page"),
        (state.add_menu.is_some(), "add layer menu"),
        (state.layer_menu.is_some(), "layer menu"),
        (state.paste_menu.is_some(), "paste menu"),
        (state.effect_menu.is_some(), "effect menu"),
        (state.help.asking, "review question"),
        (state.save_trouble.is_some(), "save trouble alert"),
        (state.kept_aside.is_some(), "work set aside alert"),
        (state.log_trouble.is_some(), "share log trouble alert"),
    ];
    open.extend(flags.iter().filter(|(on, _)| *on).map(|(_, name)| (*name).to_owned()));
    if let Some(page) = state.help.page {
        open.push(format!("help page {page}"));
    }
    open
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Popover;

    /// Nothing open says nothing; the popover, panels, pages and alerts open are named (the core
    /// tells what changed, in its own words for both apps).
    #[test]
    fn what_the_editor_shows_open_is_named() {
        let mut state = UiState::default();
        assert!(shown(&state, false).is_empty());
        state.popover = Some(Popover::KeyRowMenu);
        state.layers_open = true;
        state.blend_page = true;
        state.help.page = Some(3);
        assert_eq!(
            shown(&state, true),
            ["brush editor", "KeyRowMenu", "layers panel", "blend mode page", "help page 3"]
        );
        // told each frame: the session says only what changed, nothing while it stays
        let session = Session::new();
        for _ in 0..100 {
            session.interface_shown(shown(&state, false));
        }
        state.popover = None;
        session.interface_shown(shown(&state, false));
    }
}
