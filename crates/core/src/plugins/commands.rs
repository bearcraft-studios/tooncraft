//! The app's commands by name (`docs/plugins.md`, Commands): everything the keyboard's shortcuts do,
//! each with a stable name a plugin runs it by, lists, and binds keys to; and a few that take
//! arguments. Names are only ever added: one that gets a better name keeps answering to the old.
//!
//! A command the core does (most) runs at once, inside the plugin's message (its change one undo
//! step with the rest of the message's); one only the interface can do (opening Export, Settings,
//! the Library, a panel, fullscreen) is queued for the app's next turn, which does it as its own
//! key does.

use serde_json::Value;

use crate::editor::Tool;
use crate::keys::{self, Shortcut};

/// One of the app's commands, as the plugins' list gives it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CommandInfo {
    pub name: String,
    pub label: String,
    pub group: String,
    /// The arguments it takes, by name.
    pub args: Vec<String>,
}

/// A command resolved from its name and arguments.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum AppCommand {
    Shortcut(Shortcut),
    /// To frame (from 1).
    GoToFrame(u32),
    /// What the transform tool holds moved by canvas pixels across and down.
    Nudge(f32, f32),
    /// The view zoomed by a factor about its middle.
    Zoom(f32),
    /// The view turned by degrees, clockwise.
    Turn(f32),
}

/// Why a command can't be run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CommandRefused {
    Unknown,
    BadArguments,
}

fn tool_name(tool: Tool) -> &'static str {
    match tool {
        Tool::Pointer => "pointer",
        Tool::Selection => "selection",
        Tool::Brush => "brush",
        Tool::Eraser => "eraser",
        Tool::Smudge => "smudge",
        Tool::Fill => "fill",
        Tool::Pipette => "pipette",
        Tool::Text => "text",
        Tool::Path => "path",
        Tool::Bone => "bone",
        Tool::Mesh => "mesh",
    }
}

/// A tool by the name plugins use for it.
pub(crate) fn tool_named(name: &str) -> Option<Tool> {
    use Tool as T;
    [T::Pointer, T::Selection, T::Brush, T::Eraser, T::Smudge, T::Fill, T::Pipette, T::Text, T::Path, T::Bone, T::Mesh]
        .into_iter()
        .find(|t| tool_name(*t) == name)
}

pub(crate) fn tool_label(tool: Tool) -> &'static str {
    tool_name(tool)
}

/// A shortcut's stable command name and its group. Never change one: add.
pub(crate) fn shortcut_name(s: Shortcut) -> (String, &'static str) {
    use Shortcut as S;
    let (name, group) = match s {
        S::Undo => ("edit.undo", "Edit"),
        S::Redo => ("edit.redo", "Edit"),
        S::Copy => ("edit.copy", "Edit"),
        S::Paste => ("edit.paste", "Edit"),
        S::Duplicate => ("edit.duplicate", "Edit"),
        S::Delete => ("edit.delete", "Edit"),
        S::SelectAllLayers => ("edit.select-all-layers", "Edit"),
        S::CopyAnimationLayer => ("row.copy", "Timeline"),
        S::AddAnimationLayer => ("row.add", "Timeline"),
        S::AnimationLayerVisibility => ("row.visibility", "Timeline"),
        S::AnimationLayerLock => ("row.lock", "Timeline"),
        S::AddDrawing => ("drawing.add", "Timeline"),
        S::DuplicateDrawing => ("drawing.duplicate", "Timeline"),
        S::ExtendDrawing => ("drawing.extend", "Timeline"),
        S::PreviousDrawing => ("drawing.previous", "Timeline"),
        S::NextDrawing => ("drawing.next", "Timeline"),
        S::PreviousFrame => ("frame.previous", "Timeline"),
        S::NextFrame => ("frame.next", "Timeline"),
        S::FirstFrame => ("frame.first", "Timeline"),
        S::LastFrame => ("frame.last", "Timeline"),
        S::PlayPause => ("playback.play-pause", "Timeline"),
        S::AddDrawingLayer => ("layer.add", "Layers"),
        S::DrawingLayerVisibility => ("layer.visibility", "Layers"),
        S::DrawingLayerLock => ("layer.lock", "Layers"),
        S::Tool { tool } => return (format!("tool.{}", tool_name(tool)), "Tools"),
        S::SmallerBrush => ("brush.smaller", "Tools"),
        S::LargerBrush => ("brush.larger", "Tools"),
        S::WeakerBrush => ("brush.weaker", "Tools"),
        S::StrongerBrush => ("brush.stronger", "Tools"),
        S::Export => ("app.export", "App"),
        S::Settings => ("app.settings", "App"),
        S::Library => ("app.library", "App"),
        S::Fullscreen => ("app.fullscreen", "App"),
        S::DrawingGuides => ("guides.toggle", "Guides"),
        S::Ruler => ("guides.ruler", "Guides"),
        S::EditDrawingGuides => ("guides.edit", "Guides"),
        S::ColourPicker => ("panel.colour-picker", "Panels"),
        S::Timeline => ("panel.timeline", "Panels"),
        S::DrawingLayerList => ("panel.layers", "Panels"),
        S::Properties => ("panel.properties", "Panels"),
        S::CloseMenu => ("panel.close-menu", "Panels"),
        S::ZoomIn => ("view.zoom-in", "View"),
        S::ZoomOut => ("view.zoom-out", "View"),
        S::ZoomToFit => ("view.fit", "View"),
        S::RotateClockwise => ("view.rotate-clockwise", "View"),
        S::RotateAnticlockwise => ("view.rotate-anticlockwise", "View"),
        S::FlipCanvasX => ("view.flip-horizontal", "View"),
        S::FlipCanvasY => ("view.flip-vertical", "View"),
        S::MoveLeft => ("transform.left", "Transform"),
        S::MoveRight => ("transform.right", "Transform"),
        S::MoveUp => ("transform.up", "Transform"),
        S::MoveDown => ("transform.down", "Transform"),
        S::MoveLeftFar => ("transform.left-far", "Transform"),
        S::MoveRightFar => ("transform.right-far", "Transform"),
        S::MoveUpFar => ("transform.up-far", "Transform"),
        S::MoveDownFar => ("transform.down-far", "Transform"),
        S::LargerInterface => ("interface.larger", "Interface"),
        S::SmallerInterface => ("interface.smaller", "Interface"),
        S::AutomaticInterface => ("interface.automatic", "Interface"),
    };
    (name.to_owned(), group)
}

/// The commands that take arguments: their names, labels, groups and arguments.
const WITH_ARGUMENTS: [(&str, &str, &str, &[&str]); 4] = [
    ("frame.go", "Go to Frame", "Timeline", &["frame"]),
    ("transform.nudge", "Move by", "Transform", &["dx", "dy"]),
    ("view.zoom", "Zoom by", "View", &["by"]),
    ("view.turn", "Turn by", "View", &["degrees"]),
];

/// Every one of the app's commands, in the order the keyboard's list has them, then those taking
/// arguments.
pub(crate) fn app_commands() -> Vec<CommandInfo> {
    let mut out: Vec<CommandInfo> = keys::all()
        .into_iter()
        .map(|s| {
            let (name, group) = shortcut_name(s);
            CommandInfo { name, label: keys::label(s).to_owned(), group: group.to_owned(), args: Vec::new() }
        })
        .collect();
    out.extend(WITH_ARGUMENTS.iter().map(|(name, label, group, args)| CommandInfo {
        name: (*name).to_owned(),
        label: (*label).to_owned(),
        group: (*group).to_owned(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
    }));
    out
}

/// Whether `name` is one of the app's commands.
pub(crate) fn is_app_command(name: &str) -> bool {
    WITH_ARGUMENTS.iter().any(|(n, ..)| *n == name) || keys::all().into_iter().any(|s| shortcut_name(s).0 == name)
}

/// The shortcut named `name`, if one is.
pub(crate) fn shortcut_named(name: &str) -> Option<Shortcut> {
    keys::all().into_iter().find(|s| shortcut_name(*s).0 == name)
}

fn number(args: &Value, name: &str) -> Result<f64, CommandRefused> {
    args.get(name).and_then(Value::as_f64).filter(|v| v.is_finite()).ok_or(CommandRefused::BadArguments)
}

/// The command `name` with `args`.
pub(crate) fn resolve(name: &str, args: &Value) -> Result<AppCommand, CommandRefused> {
    match name {
        "frame.go" => {
            let frame = number(args, "frame")?;
            if !(1.0..=1_000_000.0).contains(&frame) {
                return Err(CommandRefused::BadArguments);
            }
            Ok(AppCommand::GoToFrame(frame as u32))
        }
        "transform.nudge" => {
            let (dx, dy) = (number(args, "dx")?, number(args, "dy")?);
            if dx.abs() > 100_000.0 || dy.abs() > 100_000.0 {
                return Err(CommandRefused::BadArguments);
            }
            Ok(AppCommand::Nudge(dx as f32, dy as f32))
        }
        "view.zoom" => {
            let by = number(args, "by")?;
            if !(0.01..=100.0).contains(&by) {
                return Err(CommandRefused::BadArguments);
            }
            Ok(AppCommand::Zoom(by as f32))
        }
        "view.turn" => {
            let degrees = number(args, "degrees")?;
            if degrees.abs() > 3600.0 {
                return Err(CommandRefused::BadArguments);
            }
            Ok(AppCommand::Turn(degrees as f32))
        }
        _ => shortcut_named(name).map(AppCommand::Shortcut).ok_or(CommandRefused::Unknown),
    }
}

/// Whether only the interface can do `s` (it opens a page or a panel, or fills the screen).
pub(crate) fn interface_only(s: Shortcut) -> bool {
    use Shortcut as S;
    matches!(
        s,
        S::Export
            | S::Settings
            | S::Library
            | S::Fullscreen
            | S::ColourPicker
            | S::DrawingLayerList
            | S::Properties
            | S::CloseMenu
    )
}

/// Runs `command`'s core part on `st` at time `now`: whether it did anything.
pub(crate) fn run(st: &mut crate::State, command: AppCommand, now: f64) -> bool {
    use tooncraft_engine::geom::Vec2;
    let e = &mut st.editor;
    let vp = e.viewport();
    let [l, t, r, b] = vp.insets;
    let centre = Vec2::new(l + (vp.width - l - r) / 2.0, t + (vp.height - t - b) / 2.0);
    match command {
        AppCommand::Shortcut(s) => match crate::interface_size::size_key(s) {
            Some(k) => {
                st.interface_size_key(k);
                true
            }
            None => {
                if matches!(s, Shortcut::Undo | Shortcut::Redo) {
                    st.editor.undo_asked_by("a plugin");
                }
                keys::run(&mut st.editor, s, now)
            }
        },
        AppCommand::GoToFrame(frame) => {
            e.go_to_frame(frame);
            true
        }
        AppCommand::Nudge(dx, dy) => e.nudge(dx, dy),
        AppCommand::Zoom(by) => {
            e.gesture(centre, Vec2::ZERO, by, 0.0);
            true
        }
        AppCommand::Turn(degrees) => {
            e.gesture(centre, Vec2::ZERO, 1.0, degrees.to_radians());
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_a_name_of_its_own_and_resolves_to_itself() {
        let all = app_commands();
        let names: std::collections::HashSet<_> = all.iter().map(|c| c.name.clone()).collect();
        assert_eq!(names.len(), all.len());
        assert_eq!(all.len(), keys::all().len() + WITH_ARGUMENTS.len());
        for s in keys::all() {
            assert_eq!(resolve(&shortcut_name(s).0, &Value::Null), Ok(AppCommand::Shortcut(s)));
        }
        assert_eq!(resolve("edit.explode", &Value::Null), Err(CommandRefused::Unknown));
        assert_eq!(resolve("frame.go", &serde_json::json!({ "frame": 0 })), Err(CommandRefused::BadArguments));
        assert_eq!(resolve("frame.go", &serde_json::json!({ "frame": 12 })), Ok(AppCommand::GoToFrame(12)));
        assert!(is_app_command("tool.brush") && is_app_command("view.zoom") && !is_app_command("tool.hammer"));
    }

    /// The names plugins were promised, kept in `docs/plugin-commands-1.txt`: none may stop
    /// resolving.
    #[test]
    fn the_promised_command_names_still_resolve() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/plugin-commands-1.txt");
        let text = std::fs::read_to_string(path).unwrap();
        let mut count = 0;
        for name in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            assert!(is_app_command(name), "{name} is promised but isn't a command any more");
            count += 1;
        }
        assert_eq!(count, app_commands().len());
    }
}
