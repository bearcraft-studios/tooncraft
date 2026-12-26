//! The tool's name over the canvas: a tool picked from the bar shows "<name> Tool" in the
//! foreground's colour, centred across the screen just below the top bar, with nothing behind it.
//! It shows at full strength at once, holds a moment, then fades out. Going back to a tool by
//! other means (the pipette's tap, a long press letting go) shows none. The bone and mesh bars'
//! modes show their own words ("Add Bones Tool", "Cut Mesh Tool" …) when one is newly picked.

use super::bone_tool::BoneMode;
use super::mesh_tool::MeshMode;
use super::{Editor, Tool};

/// The label's text size, its capitals' middle below the top bar (points), how long it holds at
/// full strength and how long it then takes to fade out (seconds).
pub const TOOL_BANNER_SIZE: f32 = 16.0;
pub const TOOL_BANNER_BELOW_BAR: f32 = 24.86;
pub const TOOL_BANNER_HOLD: f64 = 0.52;
pub const TOOL_BANNER_FADE: f64 = 0.45;

/// The tool's name as it shows: its text, the middle of its line (`x` across, `y` down,
/// interface units), its size, colour (0xRRGGBB) and strength (0..1); and in how many seconds it
/// next changes (0 while it fades: every frame).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ToolBanner {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub colour: u32,
    pub alpha: f32,
    pub redraw_in: f32,
}

impl Tool {
    /// The tool's short name.
    pub fn name(self) -> &'static str {
        match self {
            Tool::Pointer => "Transform",
            Tool::Selection => "Selection",
            Tool::Brush => "Brush",
            Tool::Eraser => "Eraser",
            Tool::Smudge => "Smudge",
            Tool::Fill => "Fill",
            Tool::Pipette => "Pipette",
            Tool::Text => "Text",
            Tool::Path => "Path",
            Tool::Bone => "Bone",
            Tool::Mesh => "Mesh",
        }
    }
}

impl BoneMode {
    /// What the bone bar's button for it reads as when picked.
    pub fn banner(self) -> &'static str {
        match self {
            BoneMode::Add => "Add Bones Tool",
            BoneMode::Transform => "Transform Bones Tool",
        }
    }
}

impl MeshMode {
    /// What the mesh bar's button for it reads as when picked.
    pub fn banner(self) -> &'static str {
        match self {
            MeshMode::Add => "Add Mesh Tool",
            MeshMode::Cut => "Cut Mesh Tool",
            MeshMode::Transform => "Transform Mesh Tool",
            MeshMode::Smudge => "Smudge Mesh Tool",
        }
    }
}

/// How strongly the label shows `since` seconds after the tool was picked, and in how many
/// seconds that next changes; none once it has gone.
pub fn banner_strength(since: f64) -> Option<(f32, f32)> {
    if !since.is_finite() || since < 0.0 {
        return Some((1.0, 0.0));
    }
    if since < TOOL_BANNER_HOLD {
        return Some((1.0, (TOOL_BANNER_HOLD - since) as f32));
    }
    let t = (since - TOOL_BANNER_HOLD) / TOOL_BANNER_FADE;
    (t < 1.0).then_some(((1.0 - t) as f32, 0.0))
}

impl Editor {
    /// Picks `tool` from the bar at time `now` (seconds): as [`Editor::tap_tool`], and a tool
    /// newly taken up shows its name for a moment. True when it was already in hand.
    pub fn tap_tool_from_bar(&mut self, tool: Tool, now: f64) -> bool {
        let again = self.take_tool(tool, true);
        if !again && self.tool == tool {
            self.tool_banner = Some((tool, now, None));
        }
        again
    }

    /// The bone bar's `mode` button at time `now`: as [`Editor::pick_bone_mode`], and the mode's
    /// words over the canvas when the tool or the mode changes.
    pub fn pick_bone_mode_from_bar(&mut self, mode: BoneMode, now: f64) {
        let before = (self.tool, self.bone_mode());
        self.pick_bone_mode(mode);
        if self.tool == Tool::Bone && self.bone_mode() == mode && before != (Tool::Bone, mode) {
            self.tool_banner = Some((Tool::Bone, now, Some(mode.banner())));
        }
    }

    /// The mesh bar's `mode` button at time `now`, as [`Editor::pick_bone_mode_from_bar`].
    pub fn pick_mesh_mode_from_bar(&mut self, mode: MeshMode, now: f64) {
        let before = (self.tool, self.mesh_mode());
        self.pick_mesh_mode(mode);
        if self.tool == Tool::Mesh && self.mesh_mode() == mode && before != (Tool::Mesh, mode) {
            self.tool_banner = Some((Tool::Mesh, now, Some(mode.banner())));
        }
    }

    /// The words the tool in hand shows when picked (its mode's for the bone and mesh tools).
    fn mode_banner(&self) -> Option<&'static str> {
        match self.tool {
            Tool::Bone => Some(self.bone_mode().banner()),
            Tool::Mesh => Some(self.mesh_mode().banner()),
            _ => None,
        }
    }

    /// The tool's name over the canvas at time `now`, while it shows.
    pub fn tool_banner(&self, now: f64) -> Option<ToolBanner> {
        let (tool, since, words) = self.tool_banner?;
        // another tool since (the pipette's tap, a long press), or another mode, takes it away
        if tool != self.tool || words.is_some_and(|w| Some(w) != self.mode_banner()) {
            return None;
        }
        let (alpha, redraw_in) = banner_strength(now - since)?;
        let vp = self.viewport();
        let density = vp.density.max(1e-3);
        Some(ToolBanner {
            text: words.map_or_else(|| format!("{} Tool", tool.name()), str::to_owned),
            x: vp.width / density / 2.0,
            y: vp.insets[1] / density + TOOL_BANNER_BELOW_BAR,
            size: TOOL_BANNER_SIZE,
            colour: crate::chrome::theme_of(self.light).foreground,
            alpha,
            redraw_in,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Viewport;
    use tooncraft_engine::geom::Vec2;
    use tooncraft_engine::project::Project;

    /// The reference's landscape screen (1133 × 744 points at 2 pixels a point) with its top bar.
    fn editor() -> Editor {
        let mut e = Editor::new(Project::new("t", 1920, 1080, 24));
        e.set_viewport(Viewport { width: 2266.0, height: 1488.0, density: 2.0, insets: [100.0, 100.0, 100.0, 140.0] });
        e
    }

    #[test]
    fn a_tool_picked_from_the_bar_shows_its_name_where_measured() {
        let mut e = editor();
        assert!(e.tool_banner(0.0).is_none());
        assert!(!e.tap_tool_from_bar(Tool::Eraser, 10.0));
        let b = e.tool_banner(10.0).unwrap();
        assert_eq!((b.text.as_str(), b.alpha, b.size), ("Eraser Tool", 1.0, 16.0));
        // the capture's "Brush Tool": ink 1059–1207 px across (its middle 566.75 points, the
        // screen's 566.5 with the glyphs' bearings), the B's stem 138.45–161 px down: capitals 11.28
        // points tall (the 16-point labels' of the top bar: "Projects" has the same 22.55 px), their
        // middle 74.86 points down, 24.86 below the 50-point top bar
        assert_eq!(b.x, 566.5);
        assert!((b.x - (1059.0 + 1208.0) / 4.0).abs() <= 0.25);
        let stem_middle = (138.45 + 161.0) / 2.0 / 2.0;
        assert!((b.y - stem_middle).abs() < 0.01, "{} against {stem_middle}", b.y);
        // the foreground: #EEEEEE (the capture's stems 237–238 through the screen's colour space)
        assert_eq!(b.colour, 0xEEEEEE);
        e.set_light_theme(true);
        assert_eq!(e.tool_banner(10.0).map(|b| b.colour), Some(crate::chrome::LIGHT.foreground));
    }

    #[test]
    fn the_name_holds_about_half_a_second_then_fades_out_over_045() {
        let mut e = editor();
        e.tap_tool_from_bar(Tool::Pipette, 100.0);
        // the capture's frames: on at 0.706 s, still whole at 1.223, gone by 1.672 (0.52 + 0.45)
        let at = |t: f64| e.tool_banner(100.0 + t).map(|b| ((b.alpha * 1000.0).round() / 1000.0, b.redraw_in));
        assert_eq!(at(0.0).map(|a| a.0), Some(1.0));
        assert!(at(0.0).is_some_and(|(_, r)| (r - 0.52).abs() < 1e-5));
        assert_eq!(at(0.5).map(|a| a.0), Some(1.0));
        assert_eq!(at(0.52 + 0.225), Some((0.5, 0.0)));
        assert_eq!(at(0.52 + 0.36), Some((0.2, 0.0)));
        assert_eq!(at(0.98), None);
        assert_eq!(at(5.0), None);
        // a clock behind the pick still shows it whole
        assert_eq!(banner_strength(-1.0), Some((1.0, 0.0)));
    }

    #[test]
    fn only_a_new_tool_from_the_bar_shows_its_name() {
        let mut e = editor();
        // the tool already in hand: none (a second tap opens its options)
        assert!(e.tap_tool_from_bar(Tool::Brush, 1.0));
        assert!(e.tool_banner(1.0).is_none());
        // picked by a shortcut (not the bar): none
        e.pick_tool(Tool::Fill);
        assert!(e.tool_banner(1.1).is_none());
        // from the bar: its own name, the one before gone at once
        e.tap_tool_from_bar(Tool::Pointer, 2.0);
        e.tap_tool_from_bar(Tool::Selection, 2.1);
        assert_eq!(e.tool_banner(2.1).map(|b| b.text), Some("Selection Tool".into()));
        // the pipette's tap putting the tool before back shows none
        e.tap_tool_from_bar(Tool::Pipette, 3.0);
        assert!(e.tool_banner(3.0).is_some());
        e.set_pen_time(3.1);
        assert!(e.stroke_begin(Vec2::new(500.0, 500.0), 1.0));
        e.set_pen_time(3.15);
        e.stroke_end();
        assert_eq!(e.tool(), Tool::Selection);
        assert!(e.tool_banner(3.2).is_none());
        // every tool's name, and the bone and mesh modes' words
        let modes: Vec<&str> = [BoneMode::Add, BoneMode::Transform].map(BoneMode::banner).into_iter().collect();
        assert_eq!(modes, ["Add Bones Tool", "Transform Bones Tool"]);
        let modes: Vec<&str> = MeshMode::ALL.map(MeshMode::banner).into_iter().collect();
        assert_eq!(modes, ["Add Mesh Tool", "Cut Mesh Tool", "Transform Mesh Tool", "Smudge Mesh Tool"]);
        let names: Vec<&str> = Tool::ALL.iter().map(|t| t.name()).collect();
        assert_eq!(names, ["Transform", "Selection", "Brush", "Eraser", "Smudge", "Fill", "Pipette", "Text", "Path"]);
    }

    #[test]
    fn the_bone_and_mesh_bars_show_their_modes_words_when_one_is_newly_picked() {
        let mut e = editor();
        assert!(e.add_effect(false, tooncraft_engine::effects::MESH));
        // selecting the effect took the mesh tool up in add mode: no words
        assert_eq!((e.tool(), e.mesh_mode()), (Tool::Mesh, MeshMode::Add));
        assert!(e.tool_banner(1.0).is_none());
        // the mode already lit: none; another: its words, no "Tool" twice
        e.pick_mesh_mode_from_bar(MeshMode::Add, 1.0);
        assert!(e.tool_banner(1.0).is_none());
        e.pick_mesh_mode_from_bar(MeshMode::Cut, 2.0);
        assert_eq!(e.tool_banner(2.0).map(|b| b.text), Some("Cut Mesh Tool".into()));
        // the same timing as the tools' names
        assert!(e.tool_banner(2.0 + 0.52 + 0.45).is_none());
        // a mode changed by other means takes the words away
        e.pick_mesh_mode_from_bar(MeshMode::Transform, 3.0);
        e.pick_mesh_mode(MeshMode::Add);
        assert!(e.tool_banner(3.1).is_none());
        // the bones' bar
        let mut e = editor();
        assert!(e.add_effect(false, tooncraft_engine::effects::BONES));
        assert_eq!(e.tool(), Tool::Bone);
        e.pick_bone_mode_from_bar(BoneMode::Transform, 4.0);
        assert_eq!(e.tool_banner(4.0).map(|b| b.text), Some("Transform Bones Tool".into()));
        e.pick_bone_mode_from_bar(BoneMode::Add, 5.0);
        assert_eq!(e.tool_banner(5.0).map(|b| b.text), Some("Add Bones Tool".into()));
    }
}
