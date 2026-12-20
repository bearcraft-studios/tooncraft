//! What the interfaces ask of the mesh tool (the left bar it brings while a Mesh effect is
//! selected: back, add, cut, transform, smudge; the add button's popover and its alert; what it
//! shows over the canvas) and of Warp mode's alert. The Warp effect's points come with the transform
//! tool's gizmo, their depth menu as its menu.

use crate::Session;
use crate::editor::{EffectCard, MeshBar, MeshGizmo, MeshMode, MeshPrompt, WarpAnswer, WarpPrompt};
use crate::settings_api::keep_settings;

/// The add button's popover's sizes: its width, height and corners; the bar on top with its title
/// (its size and left inset). Its rows ([`Session::mesh_card`]) lie under the bar, as wide as it is.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MeshPopoverLooks {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub bar: f32,
    pub title: String,
    pub title_size: f32,
    pub title_x: f32,
}

#[uniffi::export]
impl Session {
    /// The left bar's mesh tools, while a Mesh effect is selected in the Effects card: which of
    /// add, cut, transform and smudge is lit. None: the usual tools.
    pub fn mesh_bar(&self) -> Option<MeshBar> {
        self.edit(|e| e.mesh_bar())
    }

    /// The mesh bar's `mode` button: the mesh tool in that mode, its words over the canvas for a
    /// moment when newly picked ([`Session::tool_banner`]).
    pub fn pick_mesh_mode(&self, mode: MeshMode) {
        let now = self.shared.now();
        self.with(|st| {
            st.editor.pick_mesh_mode_from_bar(mode, now);
            keep_settings(st);
        });
    }

    /// The add button's popover's sizes, for the rows it has now.
    pub fn mesh_popover_looks(&self) -> MeshPopoverLooks {
        use crate::chrome as k;
        let rows: f32 = self.mesh_card().rows.iter().map(|r| r.height).sum();
        MeshPopoverLooks {
            width: k::MESH_POPOVER_WIDTH,
            height: k::LIQUIFY_BAR + rows + k::MESH_POPOVER_FOOT,
            radius: k::LIQUIFY_RADIUS,
            bar: k::LIQUIFY_BAR,
            title: "Add Mesh".to_owned(),
            title_size: k::LIQUIFY_TITLE,
            title_x: k::LIQUIFY_TITLE_X,
        }
    }

    /// The add button's popover's rows: Point Spacing and Generate Mesh (they answer through the
    /// settings cards' calls).
    pub fn mesh_card(&self) -> EffectCard {
        self.edit(|e| e.mesh_card())
    }

    /// Generate Mesh over a mesh with keys or bones bound to it: the alert asking whether it may go.
    pub fn mesh_prompt(&self) -> Option<MeshPrompt> {
        self.edit(|e| e.mesh_prompt())
    }

    /// The alert's answer: whether the mesh was laid anew.
    pub fn answer_mesh_prompt(&self, replace: bool) -> bool {
        self.edit(|e| e.answer_mesh_prompt(replace))
    }

    /// The mesh bar's back button: the mesh let go, the transform tool picked.
    pub fn mesh_back(&self) {
        self.edit(|e| e.mesh_back());
    }

    /// The mesh's triangles and points over the canvas while the mesh tool is in hand.
    pub fn mesh_gizmo(&self) -> Option<MeshGizmo> {
        self.edit(|e| e.mesh_gizmo())
    }

    /// Warp mode picked on a layer with no selection and no Warp effect: the alert asking whether
    /// to add one (or, on a pixel layer, to bend its pixels once).
    pub fn warp_prompt(&self) -> Option<WarpPrompt> {
        self.edit(|e| e.warp_prompt())
    }

    /// The alert's answer.
    pub fn answer_warp_prompt(&self, answer: WarpAnswer) -> bool {
        self.edit(|e| e.answer_warp_prompt(answer))
    }
}

#[cfg(test)]
mod tests {
    use crate::{Session, Tool};

    #[test]
    fn a_mesh_effect_brings_the_mesh_bar() {
        let s = Session::new();
        assert!(s.mesh_bar().is_none());
        s.add_effect(false, 123);
        // a new mesh has no points: add mode
        assert_eq!(s.tool_state().tool, Tool::Mesh);
        let bar = s.mesh_bar().unwrap();
        assert!(bar.add && !bar.cut && !bar.transform);
        s.pick_mesh_mode(crate::MeshMode::Cut);
        assert!(s.mesh_bar().unwrap().cut);
        assert!(!s.tool_state().sliders);
        // the smudge brings the top bar's sliders, its own
        s.pick_mesh_mode(crate::MeshMode::Smudge);
        let bar = s.mesh_bar().unwrap();
        assert!(bar.smudge && !bar.add && !bar.cut && !bar.transform);
        let t = s.tool_state();
        assert!(t.sliders);
        assert_eq!((t.size_px, t.strength), (200.0, 1.0));
        s.set_brush_size(1.0);
        s.set_brush_strength(0.5);
        assert_eq!((s.tool_state().size_px, s.tool_state().strength), (1000.0, 0.5));
        s.mesh_back();
        assert!(s.mesh_bar().is_none());
        assert_eq!(s.tool_state().tool, Tool::Pointer);
        // the smudge brush's own are as they were
        s.tap_tool(Tool::Smudge);
        assert!(s.tool_state().size_px != 1000.0 && s.tool_state().strength == 1.0);
    }

    /// The smudge's ring shows round what it pushes while the pen is down, as large as it pushes on
    /// the screen; a pen hovering shows it as a brush's, where Settings' hover preview is on.
    #[test]
    fn the_smudge_shows_its_ring_while_it_pushes() {
        use crate::{Phase, PointerEvent, PointerKind, Pref, SettingsControl};
        let s = Session::new();
        s.set_viewport(1920.0, 1200.0, 2.0, 0.0, 0.0, 0.0, 0.0);
        s.with(|st| {
            st.editor.add_drawing();
            let l = &mut st.editor.current_drawing_mut().unwrap().layers[0];
            l.pixels.paste(600, 300, 400, 400, &vec![255; 400 * 400 * 4]);
        });
        s.add_effect(false, 123);
        assert!(s.press_effect_button(false, s.mesh_card().id, crate::editor::EffectControl::MeshGenerate));
        let pen = |phase, x: f32| {
            let m = s.view_map();
            s.pointer(PointerEvent {
                id: 1,
                phase,
                kind: PointerKind::Pen,
                x: m[0] * x + m[2] * 500.0 + m[4],
                y: m[1] * x + m[3] * 500.0 + m[5],
                pressure: 0.5,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time: 0.0,
            });
            m[0] * x + m[2] * 500.0 + m[4]
        };
        s.pick_mesh_mode(crate::MeshMode::Transform);
        pen(Phase::Down, 800.0);
        assert!(s.brush_cursor().is_none(), "none in transform mode");
        pen(Phase::Up, 800.0);
        s.pick_mesh_mode(crate::MeshMode::Smudge);
        assert!(s.brush_cursor().is_none(), "none before the pen is down");
        pen(Phase::Down, 800.0);
        let x = pen(Phase::Move, 830.0);
        let ring = s.brush_cursor().unwrap();
        let m = s.view_map();
        let scale = (m[0] * m[3] - m[1] * m[2]).abs().sqrt();
        // 200 canvas pixels, in interface units
        assert!((ring.width - 200.0 * scale / 2.0).abs() < 0.01 && ring.height == ring.width, "{ring:?}");
        assert!((ring.x - x / 2.0).abs() < 0.01 && ring.outline.is_empty() && ring.opacity == 1.0, "{ring:?}");
        pen(Phase::Up, 830.0);
        assert!(s.brush_cursor().is_none());
        s.pen_hover(900.0, 600.0, 0.0, 0.0, 0.0);
        assert!(s.brush_cursor().is_none());
        s.settings_toggle(SettingsControl::Pref { pref: Pref::HoverPreview }, true);
        let ring = s.brush_cursor().unwrap();
        assert_eq!((ring.x, ring.y), (450.0, 300.0));
    }

    /// The add popover as measured: 260 x 183, its bar 50, the slider's row 63, the button's 50 and
    /// 20 under them; its rows answer through the settings cards' calls.
    #[test]
    fn the_add_popover_holds_point_spacing_and_generate_mesh() {
        use crate::editor::{EffectControl, EffectRowKind};
        let s = Session::new();
        s.add_effect(false, 123);
        let l = s.mesh_popover_looks();
        assert_eq!((l.width, l.height, l.bar, l.title.as_str()), (260.0, 183.0, 50.0, "Add Mesh"));
        let spacing = |s: &Session| {
            let card = s.mesh_card();
            assert_eq!(card.rows.len(), 2);
            assert_eq!((card.rows[0].label.as_str(), card.rows[1].label.as_str()), ("Point Spacing", "Generate Mesh"));
            assert!(matches!(card.rows[1].kind, EffectRowKind::Button { .. }));
            match &card.rows[0].kind {
                EffectRowKind::Slider { value, min, max, text, .. } => (*value, *min, *max, text.clone()),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(spacing(&s), (1.0, 0.5, 5.0, "100%".into()));
        let id = s.mesh_card().id;
        assert!(s.set_effect_number(false, id, EffectControl::MeshSpacing, 0.67));
        assert_eq!(spacing(&s).3, "67%");
        // kept within its ends
        s.set_effect_number(false, id, EffectControl::MeshSpacing, 90.0);
        assert_eq!(spacing(&s).0, 5.0);
        s.set_effect_number(false, id, EffectControl::MeshSpacing, 0.0);
        assert_eq!(spacing(&s).0, 0.5);
        // nothing drawn yet: no mesh, a word about it, no step to undo
        let steps = s.tool_state().can_undo;
        assert!(!s.press_effect_button(false, id, EffectControl::MeshGenerate));
        assert_eq!(s.take_notice().map(|n| n.text).as_deref(), Some(crate::editor::mesh_tool::NOTHING_DRAWN));
        assert_eq!(s.tool_state().can_undo, steps);
        assert!(s.mesh_prompt().is_none());
    }
}
