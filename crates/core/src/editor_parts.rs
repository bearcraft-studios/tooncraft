//! Which of the editor's parts that mostly don't show do show: one question in place of one for
//! each. The tablet's interface asked each of them (some thirty: the overlays over the canvas, the
//! alerts, the bars only a rig or a mesh brings) at every change it drew, a frame played or
//! scrubbed to and each move of a pen among them; each question crosses into the core twice and
//! holds the session once, which a tester's slow tablet's stalls showed a quarter of the time.

use crate::Session;
use crate::editor::Tool;

/// A part of the editor that shows only now and then. Its place here is its bit in
/// [`Session::parts_shown`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum EditorPart {
    /// The camera's outline (`camera_overlay`).
    Camera,
    /// The drawing guides and the ruler (`guide_overlay`).
    Guides,
    /// The transform tool's box (`transform_gizmo`): while the tool may show one.
    TransformGizmo,
    /// The outline of an area being selected (`selection_overlay`).
    SelectionOutline,
    /// The lines round an open area (`fill_flash`).
    FillFlash,
    /// The way of the eraser's trim (`trim_line`).
    TrimLine,
    /// A path's points (`path_gizmo`).
    PathGizmo,
    /// A rig's bones (`bone_gizmo`).
    BoneGizmo,
    /// A mesh's points (`mesh_gizmo`).
    MeshGizmo,
    /// A drawn shape's handles (`edit_shape_handles`).
    ShapeHandles,
    /// The crop tool's rectangle (`crop_gizmo`).
    CropGizmo,
    /// The text being edited (`text_gizmo`, its menu with it).
    TextGizmo,
    /// The pipette's loupe (`pipette_loupe`).
    PipetteLoupe,
    /// The page flip's wheel (`page_flip_wheel`).
    PageFlipWheel,
    /// The name of the tool just picked (`tool_banner`).
    ToolBanner,
    /// The transform tool's menu (`transform_menu`).
    TransformMenu,
    /// The breadcrumb of an open symbol (`symbol_path`).
    Crumb,
    /// The alerts: `scaling_prompt`, `warp_prompt`, `migrate_prompt`, `curves_alert` and
    /// `locked_group_prompt`.
    ScalingPrompt,
    WarpPrompt,
    MigratePrompt,
    CurvesAlert,
    LockedGroupPrompt,
    /// The brush editor (`brush_editor`).
    BrushEditor,
    /// The bone tools' bar (`bone_bar`) and the mesh tools' (`mesh_bar`).
    BoneBar,
    MeshBar,
    /// The colour picker floating as a panel (`colour_panel_floating`).
    ColourPanel,
    /// The open clip has sound (`has_sound`).
    Sound,
    /// The top bar's Liquify (`liquify_button`) and Edit Shape (`edit_shape_button`) buttons.
    LiquifyButton,
    EditShapeButton,
}

#[uniffi::export]
impl Session {
    /// The editor's parts that show now, each [`EditorPart`]'s bit (its place in the list): a part
    /// whose bit is off has nothing to ask the core for.
    pub fn parts_shown(&self) -> u64 {
        use EditorPart as P;
        let now = self.shared.now();
        self.with(|st| {
            let floating = st.picker.panel.floating();
            let wheel = st.touches.flip_wheel(&st.editor).is_some();
            let e = &mut st.editor;
            let menu = e.transform_menu().is_some();
            let e = &*e;
            let parts = [
                (P::Camera, e.camera_overlay().is_some()),
                (P::Guides, e.guide_overlay().is_some()),
                // (the box itself is worked out once, by the part that shows it)
                (P::TransformGizmo, e.tool() == Tool::Pointer && !e.playing()),
                (P::SelectionOutline, e.selection_overlay(0.0).is_some()),
                (P::FillFlash, e.fill_flash(now).is_some()),
                (P::TrimLine, e.trim_line().is_some()),
                (P::PathGizmo, e.path_gizmo().is_some()),
                (P::BoneGizmo, e.bone_gizmo().is_some()),
                (P::MeshGizmo, e.mesh_gizmo().is_some()),
                (P::ShapeHandles, !e.edit_shape_handles().is_empty()),
                (P::CropGizmo, e.crop_gizmo().is_some()),
                (P::TextGizmo, e.text_gizmo(false).is_some()),
                (P::PipetteLoupe, e.pipette_loupe().is_some()),
                (P::PageFlipWheel, wheel),
                (P::ToolBanner, e.tool_banner(now).is_some()),
                (P::TransformMenu, menu),
                (P::Crumb, e.symbol_path().is_some()),
                (P::ScalingPrompt, e.scaling_prompt().is_some()),
                (P::WarpPrompt, e.warp_prompt().is_some()),
                (P::MigratePrompt, e.migrate_prompt()),
                (P::CurvesAlert, e.curves_alert().is_some()),
                (P::LockedGroupPrompt, e.locked_prompt().is_some()),
                (P::BrushEditor, e.brush_edit().is_some()),
                (P::BoneBar, e.bone_bar().is_some()),
                (P::MeshBar, e.mesh_bar().is_some()),
                (P::ColourPanel, floating),
                (P::Sound, e.has_sound()),
                (P::LiquifyButton, e.liquify_shown()),
                (P::EditShapeButton, e.edit_shape_button().is_some()),
            ];
            parts.iter().filter(|(_, shown)| *shown).fold(0, |bits, (p, _)| bits | 1 << *p as u64)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Phase, PointerEvent, PointerKind, RowAddItem};

    /// Every part as the interface asks for it, by its own question.
    fn asked(s: &Session) -> u64 {
        use EditorPart as P;
        let parts = [
            (P::Camera, s.camera_overlay().is_some()),
            (P::Guides, s.guide_overlay().is_some()),
            (P::TransformGizmo, s.transform_gizmo().is_some()),
            (P::SelectionOutline, s.selection_overlay(0.0).is_some()),
            (P::FillFlash, s.fill_flash().is_some()),
            (P::TrimLine, s.trim_line().is_some()),
            (P::PathGizmo, s.path_gizmo().is_some()),
            (P::BoneGizmo, s.bone_gizmo().is_some()),
            (P::MeshGizmo, s.mesh_gizmo().is_some()),
            (P::ShapeHandles, !s.edit_shape_handles().is_empty()),
            (P::CropGizmo, s.crop_gizmo().is_some()),
            (P::TextGizmo, s.text_gizmo(false).is_some()),
            (P::PipetteLoupe, s.pipette_loupe().is_some()),
            (P::PageFlipWheel, s.page_flip_wheel().is_some()),
            (P::ToolBanner, s.tool_banner().is_some()),
            (P::TransformMenu, s.transform_menu().is_some()),
            (P::Crumb, s.symbol_path().is_some()),
            (P::ScalingPrompt, s.scaling_prompt().is_some()),
            (P::WarpPrompt, s.warp_prompt().is_some()),
            (P::MigratePrompt, s.migrate_prompt().is_some()),
            (P::CurvesAlert, s.curves_alert().is_some()),
            (P::LockedGroupPrompt, s.locked_group_prompt().is_some()),
            (P::BrushEditor, s.brush_editor().is_some()),
            (P::BoneBar, s.bone_bar().is_some()),
            (P::MeshBar, s.mesh_bar().is_some()),
            (P::ColourPanel, s.colour_panel_floating()),
            (P::Sound, s.has_sound()),
            (P::LiquifyButton, s.liquify_button().shown),
            (P::EditShapeButton, s.edit_shape_button().shown),
        ];
        parts.iter().filter(|(_, shown)| *shown).fold(0, |bits, (p, _)| bits | 1 << *p as u64)
    }

    fn touch(s: &Session, phase: Phase, x: f32, y: f32) {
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

    /// Through the editor's tools and states, the parts told in one question are those that show
    /// when each is asked for itself (the transform tool's box may be told with none to show).
    #[test]
    fn the_parts_told_at_once_are_those_each_question_finds() {
        let s = Session::with_canvas(640, 480, 24);
        s.set_viewport(1000.0, 700.0, 1.0, 50.0, 50.0, 50.0, 100.0);
        let gizmo = 1u64 << EditorPart::TransformGizmo as u64;
        let mut seen = 0;
        let mut look = |what: &str| {
            let (told, asked) = (s.parts_shown(), asked(&s));
            assert_eq!(told & !gizmo, asked & !gizmo, "{what}: {told:b} told, {asked:b} asked");
            assert!(told & gizmo >= asked & gizmo, "{what}: the transform tool's box left out");
            seen |= told;
        };
        look("a new project");
        for tool in [
            Tool::Brush,
            Tool::Smudge,
            Tool::Eraser,
            Tool::Fill,
            Tool::Selection,
            Tool::Pointer,
            Tool::Path,
            Tool::Text,
            Tool::Pipette,
        ] {
            s.tap_tool(tool);
            look(&format!("{tool:?} taken up"));
            touch(&s, Phase::Down, 400.0, 300.0);
            touch(&s, Phase::Move, 450.0, 340.0);
            look(&format!("{tool:?} pressed"));
            touch(&s, Phase::Up, 500.0, 320.0);
            look(&format!("{tool:?} let go"));
        }
        s.tap_tool(Tool::Brush);
        s.row_add(RowAddItem::Camera);
        look("a camera");
        s.toggle_guides();
        look("guides");
        s.play_pause();
        look("playing");
        s.play_pause();
        assert!(seen.count_ones() >= 6, "only {} parts ever showed", seen.count_ones());
    }
}
