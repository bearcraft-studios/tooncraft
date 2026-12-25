//! A frame of the interface drawn without a window, to a PNG, for comparing with the reference:
//! `tooncraft --snapshot out.png [WIDTHxHEIGHT] [SCALE] [fresh|expanded|drawn|...]`. Sizes in
//! interface units; the picture is SCALE pixels per unit (2 by default). The `projects…` scenes
//! and `new-project` show the projects screen over a library of sample projects made for it. Any
//! scene's name after `light-` draws it in the light theme (Settings › Appearance › Theme).
//! `ui=auto|phone|tablet|PERCENT` after the scene draws it at an interface size: WIDTHxHEIGHT is
//! then the window in the monitor's points at SCALE (the system's scale), and the interface is
//! laid out at the size the core works out for it (Automatic on a desktop, a phone or a tablet,
//! or the size picked from Settings' list).

use tooncraft_core::gpu::{Gpu, Renderer, read_texture, wgpu};
use tooncraft_core::{Phase, PointerEvent, PointerKind, ProjectLibrary, Session};

use crate::ui::{self, UiState};

pub fn run(args: &[String]) -> Result<(), String> {
    let path = args.first().ok_or("--snapshot needs a file to write")?;
    let (w, h) = args
        .get(1)
        .and_then(|s| s.split_once('x'))
        .and_then(|(a, b)| Some((a.parse::<f32>().ok()?, b.parse::<f32>().ok()?)))
        .unwrap_or((744.0, 1133.0));
    let scale: f32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(2.0);
    let scene = args.get(3).map_or("fresh", String::as_str);
    let (light, scene) = match scene.strip_prefix("light-") {
        Some(rest) => (true, rest),
        None => (false, scene),
    };
    let gpu = Gpu::headless()?;
    let session = Session::new();
    if light {
        let theme = tooncraft_core::SettingsControl::Pref { pref: tooncraft_core::Pref::Theme };
        session.settings_segment(theme, 1);
    }
    let ((w, h), scale) = match args.get(4).and_then(|a| a.strip_prefix("ui=")) {
        Some(size) => interface_sized(&session, size, (w, h), scale)?,
        None => ((w, h), scale),
    };
    ui::follow_theme(&session);
    let ctx = egui::Context::default();
    ui::prepare(&ctx);
    if scene.starts_with("projects") || scene == "new-project" {
        return projects_scene(&gpu, &ctx, path, (w, h), scale, scene);
    }
    // the drawn scene shows the sliders' labels too
    let mut state = UiState::default();
    state.labels = scene == "drawn" || scene.starts_with("layers") || scene.starts_with("properties");
    state.layers_open = scene.starts_with("layers") || scene.starts_with("properties");
    state.properties_open = scene.starts_with("properties");
    let (pw, ph) = ((w * scale).round() as u32, (h * scale).round() as u32);
    // each frame a second later, so anything fading in has finished
    let clock = std::cell::Cell::new(0.0f64);
    let input = || {
        clock.set(clock.get() + 1.0);
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))),
            time: Some(clock.get()),
            ..Default::default()
        };
        if let Some(v) = raw.viewports.get_mut(&egui::ViewportId::ROOT) {
            v.native_pixels_per_point = Some(scale);
        }
        raw
    };
    // the first frame lays the interface out (and tells the session its screen)
    let mut textures = egui::TexturesDelta::default();
    textures.append(ctx.run_ui(input(), |ui| ui::editor(ui, &session, &mut state)).textures_delta);
    stage(&session, scene, (pw as f32, ph as f32));
    if scene == "layers-menu" {
        state.layer_menu = Some((0, 175.0));
    }
    // `menu`: the burger's menu over a new project
    if scene == "menu" {
        state.popover = Some(crate::ui::Popover::Menu);
    }
    // `help`: the menu's Help, its card over a new project; `help-handbook`, `help-licenses`: a row's
    // page over it; `help-review`: Leave a Review's question
    if scene == "help" {
        state.popover = Some(crate::ui::Popover::Help);
    }
    match scene {
        "help-handbook" => state.help.page = Some(0),
        "help-licenses" => state.help.page = Some(6),
        "help-review" => state.help.asking = true,
        _ => {}
    }
    // `pipette`: the pipette picked over a new project, the colour white before (as the
    // capture's): its loupe in the middle of the screen
    if scene == "pipette" {
        open_new_project(&session);
        session.set_timeline_expanded(true);
        session.set_colour(0xFFFFFF);
        session.tap_tool(tooncraft_core::Tool::Pipette);
    }
    // `properties-blend`: the drawing layer set to Multiply, its Blend Mode picker open;
    // `properties-blend-row`: the row's picker (Pass Through first)
    if scene == "properties-blend" {
        session.choose_blend(false, 2);
        state.blend_page = true;
    }
    // `properties-effects`: the layer with a blur, a shadow and a stroke, the stroke picked
    if scene == "properties-effects" {
        for kind in [100, 101, 128] {
            session.add_effect(false, kind);
        }
    }
    // `properties-add-effect`: the Add Effect page over the panel; `properties-turbulence`: a
    // Turbulent Displace picked, its three cards; `properties-new-layer`: "+ › Layer"'s layer of no
    // kind yet, selected
    match scene {
        "properties-add-effect" => state.effects_page = true,
        // a Turbulent Displace's record kind
        "properties-turbulence" => {
            session.add_effect(false, 129);
            session.quick_guide_skip();
        }
        "properties-new-layer" => session.add_drawing_layer(),
        _ => {}
    }
    // `properties-stroke-align`: a stroke picked, its Alignment list's page pushed (set to Inside);
    // `properties-path-cap`: a hexagon's path layer, its Cap Style list's page pushed
    if scene == "properties-stroke-align" {
        session.add_effect(false, 128);
        if let Some(card) = session.effect_card(false) {
            let control = tooncraft_core::editor::EffectControl::Alignment;
            session.choose_effect_option(false, card.id, control, 2);
            state.choice_page = Some((false, card.id, control));
        }
    }
    if scene == "properties-path-cap" {
        session.add_shape(tooncraft_core::ShapePreset::Hexagon);
        let control = tooncraft_core::editor::EffectControl::PathCap;
        if let Some(card) = session.path_cards().into_iter().find(|c| c.rows.iter().any(|r| r.control == control)) {
            state.choice_page = Some((false, card.id, control));
        }
    }
    // `slider-preview`: the Size slider's preview kept after a tap on its knob (a 24 px brush);
    // `slider-preview-strength`: the Strength slider's while held (at 60 %)
    if scene == "slider-preview" || scene == "slider-preview-strength" {
        let strength = scene.ends_with("strength");
        session.set_brush_size(0.045);
        session.set_brush_strength(0.6);
        let bar = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, tooncraft_core::chrome::TOP_BAR));
        let (size, strength_rect) = crate::ui::option_rects(bar, tooncraft_core::Tool::Brush);
        let r = if strength { strength_rect } else { size };
        state.slider_preview = Some(crate::slider_preview::PreviewUi::new(strength, r, !strength));
        state.popover = Some(crate::ui::Popover::SliderPreview);
    }
    // `gradient-picker`: a hexagon's path layer filled with a linear gradient (red, a middle stop,
    // black), the colour popover open over it with the gizmo on the canvas
    if scene == "gradient-picker" {
        session.add_shape(tooncraft_core::ShapePreset::Hexagon);
        session.set_colour(0xE5_43_2B);
        session.set_colour_kind(tooncraft_core::editor::gradients::ColourKind::Linear);
        session.add_gradient_stop(0.4);
        session.set_colour(0xF2_C9_4C);
        state.popover = Some(crate::ui::Popover::Colour);
        state.popover_anchor =
            egui::pos2(w - tooncraft_core::chrome::SIDE_BAR / 2.0, tooncraft_core::chrome::TOP_BAR + 25.0);
    }
    // `gradient-swatches`: the hexagon's gradient (red, a yellow middle stop, black) put
    // in a new palette's third slot and made a recent colour, its fill then a plain colour again,
    // the colour popover open (the recent strip and the palette showing the gradient's cells);
    // `properties-gradient-well`: the same hexagon, its Properties panel's Path Style wells
    if scene == "gradient-swatches" || scene == "properties-gradient-well" {
        session.add_shape(tooncraft_core::ShapePreset::Hexagon);
        session.set_colour(0xE5_43_2B);
        session.set_colour_kind(tooncraft_core::editor::gradients::ColourKind::Linear);
        session.add_gradient_stop(0.4);
        session.set_colour(0xF2_C9_4C);
        if scene == "gradient-swatches" {
            let palette = session.add_palette();
            session.tap_palette_slot(palette, 2);
            session.colour_picker_closed();
            session.set_colour_kind(tooncraft_core::editor::gradients::ColourKind::Solid);
            state.popover = Some(crate::ui::Popover::Colour);
            state.popover_anchor =
                egui::pos2(w - tooncraft_core::chrome::SIDE_BAR / 2.0, tooncraft_core::chrome::TOP_BAR + 25.0);
        }
    }
    if scene == "properties-blend-row" {
        state.properties_tab = 1;
        state.blend_page = true;
    }
    // `layers-mask`: a thick red stroke on the top layer, masked by the stroke under it (its arrow
    // in the panel), the lower layer's menu open (Hide Mask)
    if scene == "layers-mask" {
        session.set_colour(0xE5_43_2B);
        session.set_brush_size(1.0);
        for (i, phase) in [Phase::Down, Phase::Move, Phase::Move, Phase::Up].into_iter().enumerate() {
            let t = i as f32 / 3.0;
            session.pointer(PointerEvent {
                id: 1,
                phase,
                kind: PointerKind::Pen,
                x: pw as f32 * (0.3 + 0.45 * t),
                y: ph as f32 * 0.4,
                pressure: 1.0,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time: 0.0,
            });
        }
        session.layer_action(0, tooncraft_core::LayerAction::ToggleMask);
        state.layer_menu = Some((1, 225.0));
    }
    // `layers-markers`: the row and the drawing layer locked and set as fill references
    if scene == "layers-markers" {
        session.row_action(0, tooncraft_core::RowAction::Lock);
        session.row_action(0, tooncraft_core::RowAction::SetAsFillReference);
        session.add_drawing_layer();
        session.layer_action(0, tooncraft_core::LayerAction::Lock);
        session.layer_action(1, tooncraft_core::LayerAction::SetAsFillReference);
    }
    // `layers-alpha` / `layers-alpha-menu`: a thick red stroke on the top layer, its transparency
    // locked, then a thicker blue stroke across it that colours only the red (the layer's menu
    // open: Unlock Transparency); `rowmenu-alpha`: the row's transparency locked, its menu open
    if scene == "layers-alpha" || scene == "layers-alpha-menu" {
        let thick = |colour: u32, size: f32, y0: f32, y1: f32| {
            session.set_colour(colour);
            session.set_brush_size(size);
            for (i, phase) in [Phase::Down, Phase::Move, Phase::Move, Phase::Up].into_iter().enumerate() {
                let t = i as f32 / 3.0;
                session.pointer(PointerEvent {
                    id: 1,
                    phase,
                    kind: PointerKind::Pen,
                    x: pw as f32 * (0.3 + 0.4 * t),
                    y: ph as f32 * (y0 + (y1 - y0) * t),
                    pressure: 1.0,
                    radius: 0.0,
                    tilt: 0.0,
                    orientation: 0.0,
                    time: 0.0,
                });
            }
        };
        thick(0xE5_43_2B, 0.6, 0.42, 0.42);
        session.layer_action(0, tooncraft_core::LayerAction::LockTransparency);
        thick(0x2B_6C_E5, 0.3, 0.34, 0.5);
        if scene == "layers-alpha-menu" {
            state.layer_menu = Some((0, 175.0));
        }
    }
    if scene == "rowmenu-alpha" {
        session.row_action(0, tooncraft_core::RowAction::LockTransparency);
        state.popover = Some(crate::ui::Popover::RowMenu);
        state.menu_row = 0;
        state.popover_anchor = egui::pos2(110.0, h - tooncraft_core::chrome::timeline_height(2, true) + 80.0);
    }
    // `layers-vector`: a line of the vector pen, on a vector layer of its own over the drawing
    if scene == "layers-vector" || scene.starts_with("layers-rasterize") {
        session.show_brush_collection(3);
        session.pick_brush(0);
        for (i, phase) in [Phase::Down, Phase::Move, Phase::Move, Phase::Move, Phase::Up].into_iter().enumerate() {
            let t = i as f32 / 4.0;
            session.pointer(PointerEvent {
                id: 1,
                phase,
                kind: PointerKind::Pen,
                x: pw as f32 * (0.3 + 0.3 * t),
                y: ph as f32 * (0.3 + 0.08 * (t * std::f32::consts::PI * 2.0).sin()),
                pressure: 0.8,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time: 0.0,
            });
        }
    }
    // `layers-vector-group`: two vector strokes in the Vector Group workflow (a group of two path
    // layers, opened); `properties-path`: the top one's Properties (its rounded corners and trim set)
    if scene == "layers-vector-group" || scene == "properties-path" {
        session
            .settings_segment(tooncraft_core::SettingsControl::Pref { pref: tooncraft_core::Pref::VectorWorkflow }, 1);
        session.show_brush_collection(3);
        session.pick_brush(0);
        for (k, y) in [0.3f32, 0.45].into_iter().enumerate() {
            for (i, phase) in [Phase::Down, Phase::Move, Phase::Move, Phase::Move, Phase::Up].into_iter().enumerate() {
                let t = i as f32 / 4.0;
                session.pointer(PointerEvent {
                    id: 1 + k as u64,
                    phase,
                    kind: PointerKind::Pen,
                    x: pw as f32 * (0.3 + 0.3 * t),
                    y: ph as f32 * (y + 0.06 * (t * std::f32::consts::PI * 2.0).sin()),
                    pressure: 0.8,
                    radius: 0.0,
                    tilt: 0.0,
                    orientation: 0.0,
                    time: 0.0,
                });
            }
        }
        session.set_group_collapsed(tooncraft_core::LayerList::DrawingLayers, 0, false);
        session.select_drawing_layer(1);
        if scene == "properties-path" {
            session.set_effect_number(false, 0, tooncraft_core::editor::EffectControl::PathEndTrim, 0.6);
        }
    }
    // `keyframes` / `easing`: a drawing held six frames with opacity keys, one picked (and its
    // curve's popover open)
    if scene == "keyframes" || scene == "easing" {
        session.set_timeline_expanded(true);
        for (i, phase) in [Phase::Down, Phase::Move, Phase::Up].into_iter().enumerate() {
            session.pointer(PointerEvent {
                id: 1,
                phase,
                kind: PointerKind::Pen,
                x: pw as f32 * (0.35 + 0.15 * i as f32),
                y: ph as f32 * 0.3,
                pressure: 0.8,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time: 0.0,
            });
        }
        for _ in 0..5 {
            session.extend_drawing();
        }
        session.set_keyframe_mode(true);
        session.pick_key_row(Some(3));
        session.go_to_frame(2);
        session.add_keyframe();
        session.go_to_frame(5);
        session.add_keyframe();
        session.pick_key(3, 5);
        if scene == "easing" {
            session.set_easing_kind(1);
            state.popover = Some(crate::ui::Popover::Easing);
            state.popover_anchor =
                egui::pos2(tooncraft_core::chrome::CURVES_X + 22.0, h - tooncraft_core::chrome::TIMELINE_BOTTOM);
        }
    }
    // `transform` / `transform-menu`: a stroke turned a twelfth of a turn by the Transform card,
    // the transform tool picked, the Properties panel open (and the box tapped: its menu);
    // `transform-past`: the stroke moved down across the page's bottom edge instead
    if scene == "transform" || scene == "transform-menu" || scene == "transform-past" {
        let pen = |phase, x: f32, y: f32| {
            session.pointer(PointerEvent {
                id: 1,
                phase,
                kind: PointerKind::Pen,
                x,
                y,
                pressure: 0.8,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time: 0.0,
            });
        };
        for (i, phase) in [Phase::Down, Phase::Move, Phase::Move, Phase::Up].into_iter().enumerate() {
            let t = i as f32 / 3.0;
            pen(phase, pw as f32 * (0.3 + 0.25 * t), ph as f32 * (0.3 + 0.1 * (t * std::f32::consts::PI).sin()));
        }
        session.tap_tool(tooncraft_core::Tool::Pointer);
        if scene == "transform-past" {
            session.set_transform_field(tooncraft_core::TransformField::Y, 1050.0);
        } else {
            session.set_transform_field(tooncraft_core::TransformField::Rotation, 30.0);
            state.properties_open = true;
        }
        // a tap on the middle of the box
        if scene == "transform-menu"
            && let Some(g) = session.transform_gizmo()
            && let (Some(a), Some(b)) = (g.corners.first(), g.corners.get(2))
        {
            let k = pw as f32 / w;
            let (x, y) = ((a.x + b.x) / 2.0 * k, (a.y + b.y) / 2.0 * k);
            pen(Phase::Down, x, y);
            pen(Phase::Up, x, y);
        }
    }
    // `transform-path` / `transform-path-menu`: a stroke moved on frames 5 and 9 in keyframe mode, shown on frame 3
    // with the transform tool's motion path, its middle key picked and given handles (Symmetric); and that key
    // tapped again: its menu
    if scene == "transform-path" || scene == "transform-path-menu" {
        let pen = |phase, x: f32, y: f32| {
            session.pointer(PointerEvent {
                id: 1,
                phase,
                kind: PointerKind::Pen,
                x,
                y,
                pressure: 0.8,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time: 0.0,
            });
        };
        for (i, phase) in [Phase::Down, Phase::Move, Phase::Move, Phase::Up].into_iter().enumerate() {
            let t = i as f32 / 3.0;
            pen(phase, pw as f32 * (0.3 + 0.25 * t), ph as f32 * (0.36 + 0.1 * (t * std::f32::consts::PI).sin()));
        }
        session.tap_tool(tooncraft_core::Tool::Pointer);
        for _ in 0..8 {
            session.extend_drawing();
        }
        session.set_keyframe_mode(true);
        if let Some(v) = session.transform_values() {
            session.go_to_frame(5);
            session.set_transform_field(tooncraft_core::TransformField::X, v.x + 300.0);
            session.set_transform_field(tooncraft_core::TransformField::Y, v.y + 80.0);
            session.go_to_frame(9);
            session.set_transform_field(tooncraft_core::TransformField::Y, v.y + 450.0);
        }
        session.go_to_frame(3);
        let k = pw as f32 / w;
        let tap_key = || {
            if let Some(p) = session.transform_gizmo().and_then(|g| g.path_keys.get(1).copied()) {
                pen(Phase::Down, p.x * k, p.y * k);
                pen(Phase::Up, p.x * k, p.y * k);
            }
        };
        tap_key();
        tap_key();
        session.transform_action(tooncraft_core::TransformAction::PathSymmetric);
        if scene == "transform-path-menu" {
            tap_key();
        }
    }
    // `selection`: the transform tool's second tap selects the stroke, whose pixels are then
    // dragged down and right (the canvas round the selection hatched, the resizing filter in the
    // top bar); `transform-perspective` / `transform-warp`: the selected pixels bent instead, by
    // the right side's handle (both right corners) or a grid point
    if scene == "selection" || scene == "transform-perspective" || scene == "transform-warp" {
        let pen = |phase, x: f32, y: f32| {
            session.pointer(PointerEvent {
                id: 1,
                phase,
                kind: PointerKind::Pen,
                x,
                y,
                pressure: 0.8,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time: 0.0,
            });
        };
        for (i, phase) in [Phase::Down, Phase::Move, Phase::Move, Phase::Up].into_iter().enumerate() {
            let t = i as f32 / 3.0;
            pen(phase, pw as f32 * (0.3 + 0.25 * t), ph as f32 * (0.3 + 0.1 * (t * std::f32::consts::PI).sin()));
        }
        session.tap_tool(tooncraft_core::Tool::Pointer);
        session.tap_tool(tooncraft_core::Tool::Pointer);
        let k = pw as f32 / w;
        let pull = |from: tooncraft_core::GizmoPoint, dx: f32, dy: f32| {
            pen(Phase::Down, from.x * k, from.y * k);
            pen(Phase::Move, (from.x + dx / 2.0) * k, (from.y + dy / 2.0) * k);
            pen(Phase::Move, (from.x + dx) * k, (from.y + dy) * k);
            pen(Phase::Up, (from.x + dx) * k, (from.y + dy) * k);
        };
        if scene == "transform-perspective" {
            session.set_scaling_mode(tooncraft_core::ScalingMode::Perspective);
            // the handles go round from the top left: the right side's is the fourth, moving both
            // right corners
            if let Some(side) = session.transform_gizmo().and_then(|g| g.handles.get(3).copied()) {
                pull(side, 60.0, 30.0);
            }
        } else if scene == "transform-warp" {
            session.set_scaling_mode(tooncraft_core::ScalingMode::Warp);
            if let Some(point) = session.transform_gizmo().and_then(|g| g.warp_points.get(5).copied()) {
                pull(point, -20.0, 45.0);
            }
        } else if let Some(g) = session.transform_gizmo()
            && let (Some(a), Some(b)) = (g.corners.first(), g.corners.get(2))
        {
            let k = pw as f32 / w;
            let (x, y) = ((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
            pen(Phase::Down, x * k, y * k);
            pen(Phase::Move, (x + 20.0) * k, (y + 15.0) * k);
            pen(Phase::Move, (x + 40.0) * k, (y + 30.0) * k);
            pen(Phase::Up, (x + 40.0) * k, (y + 30.0) * k);
        }
    }
    let header = h - tooncraft_core::chrome::timeline_height(2, true);
    match scene {
        "rowmenu" => {
            state.popover = Some(crate::ui::Popover::RowMenu);
            state.menu_row = 0;
            state.popover_anchor = egui::pos2(110.0, header + 80.0);
        }
        "drawingmenu" => {
            state.popover = Some(crate::ui::Popover::DrawingMenu);
            state.popover_anchor = egui::pos2(220.0 + 1.0 + 3.0 * 80.0 + 39.5, header + 80.0);
        }
        "scenes" => {
            state.popover = Some(crate::ui::Popover::Scenes);
            state.popover_anchor = egui::pos2(531.0, header);
        }
        _ => {}
    }
    // `quick-guide` / `quick-guide-effects`: the editor's quick guide (or the effects'), over the
    // editor; at a short window the card scaled down whole to stay on it
    match scene {
        "quick-guide" => session.show_quick_guide(tooncraft_core::QuickGuide::Editor),
        "quick-guide-effects" => session.show_quick_guide(tooncraft_core::QuickGuide::Effects),
        _ => {}
    }
    brush_scene(&session, &mut state, scene);
    colour_scene(&session, &mut state, scene, w);
    fill_scene(&session, &mut state, scene);
    settings_scene(&session, &mut state, scene);
    plugins_scene(&session, &mut state, scene);
    export_scene(&session, &mut state, scene);
    selection_scene(&session, &mut state, scene, w, (pw as f32, ph as f32));
    path_scene(&session, &mut state, scene, w, (pw as f32, ph as f32));
    camera_scene(&session, &mut state, scene, h, (pw as f32, ph as f32));
    guides_scene(&session, &mut state, scene, (pw as f32, ph as f32));
    liquify_scene(&session, &mut state, scene, (pw as f32, ph as f32));
    bones_scene(&session, scene, (pw as f32, ph as f32));
    bone_cards_scene(&session, &mut state, scene, (pw as f32, ph as f32));
    bone_bindings_scene(&session, &mut state, scene, (pw as f32, ph as f32));
    warp_mesh_scene(&session, scene, w, (pw as f32, ph as f32));
    made_mesh_scene(&session, &mut state, scene, (w, h), scale);
    effect_rows_scene(&session, &mut state, scene, h, (pw as f32, ph as f32));
    keyframes_all_scene(&session, scene, h, (pw as f32, ph as f32));
    let typed = text_scene(&session, scene, (pw as f32, ph as f32));
    typeface_scene(&session, &mut state, scene, (pw as f32, ph as f32));
    reorder_scene(&session, scene, (pw as f32, ph as f32));
    group_transform_scene(&session, scene, w, (pw as f32, ph as f32));
    clipboard_scene(&session, &mut state, scene, h, (pw as f32, ph as f32));
    rows_and_layers_clipboard_scene(&session, &mut state, scene, h);
    flatten_scene(&session, &mut state, scene);
    loop_scene(&session, &mut state, scene, h, (pw as f32, ph as f32));
    symbol_scene(&session, &mut state, scene, (pw as f32, ph as f32));
    library_scene(&session, &mut state, scene);
    cells_scene(&session, scene, (pw as f32, ph as f32));
    sound_scene(&session, &mut state, scene);
    video_scene(&session, &mut state, scene);
    markers_scene(&session, &mut state, scene, (w, h), (pw as f32, ph as f32));
    let pointer_frames = hierarchy_scene(&session, &mut state, scene, (w, h));
    gesture_scene(&session, scene, scale);
    if scene == "onion" || scene == "loop" {
        // over the expanded timeline of one layer (and the paper's row)
        let header = h - tooncraft_core::chrome::timeline_height(2, true);
        let x = if scene == "onion" { 173.5 } else { 223.5 };
        state.popover = Some(if scene == "onion" { crate::ui::Popover::Onion } else { crate::ui::Popover::Loop });
        state.popover_anchor = egui::pos2(x, header);
    }
    // the keyboard's events (a text typed) come with a frame of their own; then a tap on the
    // typed text's selection opens the edit menu
    if !typed.is_empty() {
        let mut first = input();
        first.events = typed;
        textures.append(ctx.run_ui(first, |ui| ui::editor(ui, &session, &mut state)).textures_delta);
        if scene == "text-select" {
            tap_text_selection(&session, scale);
        }
    }
    // `backup`: the backup reminder's card over a new project, as the editor lays it
    let card = (scene == "backup").then(|| tooncraft_core::backup::backup_card_layout(0.0, false, light));
    if card.is_some() {
        open_new_project(&session);
    }
    // (the plugin store's pictures are read on a thread, one after the other, as frames ask for them)
    let pictures_in = std::cell::Cell::new(true);
    let mut frame = |ui: &mut egui::Ui| {
        ui::editor(ui, &session, &mut state);
        pictures_in.set(state.settings.plugins.store.pictures.settled());
        if let Some(card) = &card {
            crate::backup::show(ui, &session, card, egui::Pos2::ZERO);
        }
    };
    if scene.starts_with("plugins") {
        let started = std::time::Instant::now();
        // (the sheet comes in over a few frames: its cards ask for their pictures once drawn)
        for _ in 0..6 {
            textures.append(ctx.run_ui(input(), &mut frame).textures_delta);
        }
        loop {
            textures.append(ctx.run_ui(input(), &mut frame).textures_delta);
            if pictures_in.get() || started.elapsed().as_secs() > 60 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    // a pointer's frames (a press held, moved and let go), each a second after the last
    for events in pointer_frames {
        let mut f = input();
        f.events = events;
        textures.append(ctx.run_ui(f, &mut frame).textures_delta);
    }
    textures.append(ctx.run_ui(input(), &mut frame).textures_delta);
    // (the layers' thumbnails and the brushes' previews are made on a thread of the core's)
    let coming = || {
        use tooncraft_core::pictures::PanelPictures as P;
        [P::Layers, P::BoundLayers, P::Brushes].into_iter().any(|p| session.panel_pictures_pending(p))
    };
    let started = std::time::Instant::now();
    while coming() && started.elapsed().as_secs() < 30 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        textures.append(ctx.run_ui(input(), &mut frame).textures_delta);
    }
    let mut output = ctx.run_ui(input(), &mut frame);
    textures.append(std::mem::take(&mut output.textures_delta));
    write(&gpu, &ctx, output, textures, Some(&session), (pw, ph), path)
}

/// The window `w` × `h` (the monitor's points at `scale`) at the interface size `size` (`auto`,
/// `phone`, `tablet` or a percent from Settings' list): the window in interface units and the
/// pixels per unit, as the core works them out.
fn interface_sized(session: &Session, size: &str, (w, h): (f32, f32), scale: f32) -> Result<((f32, f32), f32), String> {
    use tooncraft_core::interface_size::{DeviceKind, SIZES};
    let kind = match size {
        "phone" => DeviceKind::Phone,
        "tablet" => DeviceKind::Tablet,
        _ => DeviceKind::Desktop,
    };
    if !matches!(size, "auto" | "phone" | "tablet") {
        let percent: u32 = size.trim_end_matches('%').parse().map_err(|_| format!("no interface size {size}"))?;
        let at = SIZES.iter().position(|p| *p == percent).ok_or(format!("no interface size {size}"))?;
        let row = tooncraft_core::SettingsControl::Pref { pref: tooncraft_core::Pref::InterfaceSize };
        session.settings_choose(row, at as u32 + 1);
    }
    let s = session.interface_scale(w * scale, h * scale, scale, kind);
    log::info!(
        "interface at {:.2} ({kind:?}): {:.1} x {:.1} units, {:.3} px each",
        s.factor,
        s.width,
        s.height,
        s.density
    );
    Ok(((s.width, s.height), s.density))
}

/// Drawings' cells: `timeline-cells` (the drawn row's second drawing held over three frames: its
/// first picture over the paper, the same picture again over the grey after it, one a frame, each
/// cropped to its stroke; a row above with a short stroke, its picture cropped to it and fitted).
/// A WAV file of `seconds` of a tone of `hz` fading out over its length (made here, nothing taken
/// from anywhere).
fn tone_wav(seconds: f32, hz: f32, beat: bool) -> Vec<u8> {
    let rate = 44_100u32;
    let n = (seconds * rate as f32) as u32;
    let mut data = Vec::with_capacity(n as usize * 2);
    for i in 0..n {
        let t = i as f32 / rate as f32;
        // a beat: a short burst every half second; else a fading tone
        let env = if beat { (-(t % 0.5) * 18.0).exp() } else { 1.0 - t / seconds };
        let v = (env * 0.9 * (std::f32::consts::TAU * hz * t).sin() * 32767.0) as i16;
        data.extend_from_slice(&v.to_le_bytes());
    }
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    for v in [16u32, 1 | (1 << 16), rate, rate * 2, 2 | (16 << 16)] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    out
}

/// `sound-rows`: two sound rows (one muted) over a drawing row, the upper one's piece split and
/// selected, the timeline expanded, the Properties panel's Audio card; `sound-record`: the Audio
/// Recording sheet while recording, its meters lit. No device is opened.
fn sound_scene(session: &Session, state: &mut UiState, scene: &str) {
    if !scene.starts_with("sound-") {
        return;
    }
    state.sound.quiet();
    session.set_timeline_expanded(true);
    session.go_to_frame(3);
    session.import_sound("Beat.wav".into(), tone_wav(2.5, 180.0, true), None);
    session.row_add(tooncraft_core::RowAddItem::Layer);
    session.go_to_frame(1);
    session.import_sound("Theme.wav".into(), tone_wav(3.0, 330.0, false), None);
    if let Some(r) = session.timeline().rows.iter().find(|r| r.sound && r.name == "Beat") {
        session.set_row_muted(r.index, true);
    }
    // the top row's piece cut at frame 30, the frame inside its second part
    session.select_layer(0);
    session.go_to_frame(30);
    session.split_sound();
    session.go_to_frame(40);
    session.set_sound_volume(-6.0);
    if scene == "sound-rows" {
        state.properties_open = true;
    }
    if scene == "sound-record" {
        session.recording_open();
        session.recording_permission(true);
        session.set_recording_name("Voice".into());
        session.recording_start();
        // half scale on the left, a quarter on the right
        let chunk: Vec<u8> = (0..4410).flat_map(|_| [16_384i16, -8192]).flat_map(i16::to_le_bytes).collect();
        session.recording_push(chunk, 44_100, 2);
    }
}

fn cells_scene(session: &Session, scene: &str, (pw, ph): (f32, f32)) {
    if scene != "timeline-cells" {
        return;
    }
    session.set_onion_skin(false);
    session.go_to_frame(2);
    session.extend_drawing();
    session.extend_drawing();
    session.add_layer();
    session.go_to_frame(1);
    for (i, phase) in [Phase::Down, Phase::Move, Phase::Up].into_iter().enumerate() {
        let t = i as f32 / 2.0;
        session.pointer(PointerEvent {
            id: 1,
            phase,
            kind: PointerKind::Pen,
            x: pw * (0.6 + 0.04 * t),
            y: ph * (0.4 + 0.01 * t),
            pressure: 1.0,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: 0.0,
        });
    }
    session.go_to_frame(7);
}

/// The transform tool on groups: `layers-group-transform` (a group of two strokes over the drawing's
/// two layers, turned a little by the Transform card, its box tapped: the menu with Enter Group) and
/// `properties-group-rows` (a group of rows holding a stroked row, chosen: the gizmo round the row's
/// stroke, the Properties panel with no tabs and the group's Transform card).
fn group_transform_scene(session: &Session, scene: &str, w: f32, (pw, ph): (f32, f32)) {
    if scene != "layers-group-transform" && scene != "properties-group-rows" {
        return;
    }
    let pen = |phase, x: f32, y: f32| {
        session.pointer(PointerEvent {
            id: 1,
            phase,
            kind: PointerKind::Pen,
            x,
            y,
            pressure: 0.8,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: 0.0,
        });
    };
    let stroke = |x0: f32, y0: f32, x1: f32, y1: f32| {
        for (i, phase) in [Phase::Down, Phase::Move, Phase::Move, Phase::Up].into_iter().enumerate() {
            let t = i as f32 / 3.0;
            pen(phase, pw * (x0 + (x1 - x0) * t), ph * (y0 + (y1 - y0) * t));
        }
    };
    if scene == "properties-group-rows" {
        session.add_row_group();
        session.add_layer();
        stroke(0.2, 0.36, 0.45, 0.42);
        session.select_layer(0);
        session.tap_tool(tooncraft_core::Tool::Pointer);
        return;
    }
    // a brush on an open group paints a new layer at its top
    session.add_layer_group();
    stroke(0.18, 0.36, 0.45, 0.42);
    session.select_drawing_layer(0);
    stroke(0.2, 0.47, 0.46, 0.4);
    session.select_drawing_layer(0);
    session.tap_tool(tooncraft_core::Tool::Pointer);
    session.set_transform_field(tooncraft_core::TransformField::Rotation, 12.0);
    if let Some(g) = session.transform_gizmo()
        && let (Some(a), Some(b)) = (g.corners.first(), g.corners.get(2))
    {
        let k = pw / w;
        let (x, y) = ((a.x + b.x) / 2.0 * k, (a.y + b.y) / 2.0 * k);
        pen(Phase::Down, x, y);
        pen(Phase::Up, x, y);
    }
}

/// The drawing clipboard, over two rows each with drawings on frames 1 and 2: `timeline-paste` (the
/// top row's two drawings selected and copied by the drawing menu, then pasted on the lower row after
/// its first drawing, pushing its second one along) and `timeline-empty-menu` (the same two copied,
/// then the top row's empty fifth frame tapped twice: the empty frame's menu with Paste). `h`: the
/// screen's height in interface units, `size`: the picture's pixels.
fn clipboard_scene(session: &Session, state: &mut UiState, scene: &str, h: f32, (pw, ph): (f32, f32)) {
    use tooncraft_core::chrome::{
        FRAME_WIDTH, LAYER_COLUMN, TIMELINE_HEADER, TIMELINE_ROW, TIMELINE_RULER, frame_x, timeline_height,
    };
    use tooncraft_core::{DrawingAction, GridWindow};
    if scene != "timeline-paste" && scene != "timeline-empty-menu" {
        return;
    }
    let stroke = |x0: f32, y0: f32, x1: f32, y1: f32| {
        for (i, phase) in [Phase::Down, Phase::Move, Phase::Up].into_iter().enumerate() {
            let t = i as f32 / 2.0;
            session.pointer(PointerEvent {
                id: 1,
                phase,
                kind: PointerKind::Pen,
                x: pw * (x0 + (x1 - x0) * t),
                y: ph * (y0 + (y1 - y0) * t),
                pressure: 0.8,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time: 0.0,
            });
        }
    };
    // the first row's strokes low on the page, the second's high
    for row in 0..2 {
        if row == 1 {
            session.add_layer();
            session.go_to_frame(1);
        }
        let y = if row == 0 { 0.5 } else { 0.3 };
        stroke(0.3, y, 0.5, y - 0.04);
        session.add_drawing();
        stroke(0.45, y, 0.65, y + 0.04);
    }
    let window = GridWindow { left: 0.0, width: pw / 2.0 - LAYER_COLUMN, height: 3.0 * TIMELINE_ROW };
    let at = |row: f32, frame: u32| (frame_x(frame, FRAME_WIDTH, 0.0) + 10.0, row * TIMELINE_ROW + 10.0);
    let tap = |(x, y): (f32, f32), t: f64| {
        session.grid_press(x, y, FRAME_WIDTH, window, t);
        session.grid_release(t + 0.05)
    };
    // both of the top row's drawings selected by Select Multiple, copied from the drawing menu
    session.go_to_frame(1);
    session.drawing_action(DrawingAction::SelectMultiple);
    let (x, y) = at(0.0, 1);
    session.grid_press(x, y, FRAME_WIDTH, window, 0.0);
    let (x, y) = at(0.0, 2);
    session.grid_move(x, y, 0.1);
    session.grid_release(0.2);
    if tap(at(0.0, 1), 1.0).is_some() {
        session.drawing_action(DrawingAction::Copy);
    }
    if scene == "timeline-paste" {
        session.select_layer(1);
        session.go_to_frame(1);
        session.drawing_action(DrawingAction::Paste);
        return;
    }
    tap(at(0.0, 5), 2.0);
    if let Some(menu) = tap(at(0.0, 5), 3.0) {
        let rows_top = h - timeline_height(3, true) + TIMELINE_HEADER + TIMELINE_RULER;
        state.popover = Some(crate::ui::Popover::DrawingMenu);
        state.popover_anchor = egui::pos2(
            LAYER_COLUMN + frame_x(menu.frame, FRAME_WIDTH, 0.0) + (FRAME_WIDTH - 1.0) / 2.0,
            rows_top + menu.y,
        );
    }
}

/// Groups of rows that loop, over two rows each with drawings on frames 1 and 2:
/// `timeline-loop-menu` (the top row's two drawings selected by Select Multiple, their menu open
/// with Loop Drawings), `timeline-loop` (Loop Drawings done: a new group of rows over frames 1 to
/// 4 holding the top row, the current frame on 3, where it shows its first drawing again, the
/// group's cell selected with its grips), `timeline-group-menu` (then the group's cell tapped
/// again: its menu), `timeline-group-drag` (the group's cell held and dragged a frame on, its
/// pictures with it) and `properties-loop` / `properties-loop-list` (the group's Properties: the
/// Group card's Loop Mode, Normal; its list pushed over the panel). `h`: the screen's height in
/// interface units, `size`: the picture's pixels.
fn loop_scene(session: &Session, state: &mut UiState, scene: &str, h: f32, (pw, ph): (f32, f32)) {
    use tooncraft_core::chrome::{
        FRAME_WIDTH, LAYER_COLUMN, TIMELINE_HEADER, TIMELINE_ROW, TIMELINE_RULER, frame_x, timeline_height,
    };
    use tooncraft_core::{DrawingAction, GridWindow};
    let scenes = [
        "timeline-loop",
        "timeline-loop-menu",
        "timeline-group-menu",
        "timeline-group-drag",
        "properties-loop",
        "properties-loop-list",
    ];
    if !scenes.contains(&scene) {
        return;
    }
    let stroke = |x0: f32, y0: f32, x1: f32, y1: f32| {
        for (i, phase) in [Phase::Down, Phase::Move, Phase::Up].into_iter().enumerate() {
            let t = i as f32 / 2.0;
            session.pointer(PointerEvent {
                id: 1,
                phase,
                kind: PointerKind::Pen,
                x: pw * (x0 + (x1 - x0) * t),
                y: ph * (y0 + (y1 - y0) * t),
                pressure: 0.8,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time: 0.0,
            });
        }
    };
    // the first row's strokes low on the page, the second's (the top row) high
    for row in 0..2 {
        if row == 1 {
            session.add_layer();
            session.go_to_frame(1);
        }
        let y = if row == 0 { 0.5 } else { 0.42 };
        stroke(0.3, y, 0.5, y - 0.04);
        session.add_drawing();
        stroke(0.45, y, 0.65, y + 0.04);
    }
    let window = GridWindow { left: 0.0, width: pw / 2.0 - LAYER_COLUMN, height: 3.0 * TIMELINE_ROW };
    let at = |row: f32, frame: u32| (frame_x(frame, FRAME_WIDTH, 0.0) + 10.0, row * TIMELINE_ROW + 10.0);
    // both of the top row's drawings selected by Select Multiple
    session.go_to_frame(1);
    session.drawing_action(DrawingAction::SelectMultiple);
    let (x, y) = at(0.0, 1);
    session.grid_press(x, y, FRAME_WIDTH, window, 0.0);
    let (x, y) = at(0.0, 2);
    session.grid_move(x, y, 0.1);
    session.grid_release(0.2);
    let (x, y) = at(0.0, 1);
    session.grid_press(x, y, FRAME_WIDTH, window, 1.0);
    let Some(menu) = session.grid_release(1.05) else { return };
    let mut open_menu = |menu: tooncraft_core::DrawingMenuAt| {
        let rows_top = h - timeline_height(3, true) + TIMELINE_HEADER + TIMELINE_RULER;
        state.popover = Some(crate::ui::Popover::DrawingMenu);
        state.popover_anchor = egui::pos2(
            LAYER_COLUMN + frame_x(menu.frame, FRAME_WIDTH, 0.0) + (FRAME_WIDTH - 1.0) / 2.0,
            rows_top + menu.y,
        );
    };
    if scene == "timeline-loop-menu" {
        open_menu(menu);
        return;
    }
    session.drawing_action(DrawingAction::LoopDrawings);
    session.go_to_frame(3);
    if scene == "timeline-group-menu" {
        let (x, y) = at(0.0, 3);
        session.grid_press(x, y, FRAME_WIDTH, window, 2.0);
        if let Some(menu) = session.grid_release(2.05) {
            open_menu(menu);
        }
    }
    if scene == "timeline-group-drag" {
        // the group's cell held, then dragged a frame on: its pictures go with it
        let (x, y) = at(0.0, 2);
        session.grid_press(x, y, FRAME_WIDTH, window, 1.1);
        session.grid_move(x + 1.0, y, 1.7);
        session.grid_move(x + FRAME_WIDTH, y + 20.0, 2.0);
    }
    if scene == "properties-loop-list" {
        state.loop_page = true;
    }
}

/// Symbols, over the staged drawings and a second row above them with a red stroke:
/// `layers-symbol` (Create Symbol on the drawing on frame 4: the Layers panel's one layer "Layer 1"
/// with its chain badge, the canvas as it was), `layers-symbol-menu` (its menu: Edit Clip, Delete
/// without Clear), `layers-symbol-properties` (the Properties panel: Symbol Layer, the Symbol and
/// Time cards), `layers-symbol-edit` (Edit Clip: the symbol's own clip, the breadcrumb "Scene 1 ▸
/// Symbol 1", the scene's red stroke faintly behind) and `layers-symbol-rows` (the row menu's Create
/// Symbol on the drawings' row: one row of its name holding one drawing over frames 1 to 4).
fn symbol_scene(session: &Session, state: &mut UiState, scene: &str, (pw, ph): (f32, f32)) {
    use tooncraft_core::{DrawingAction, LayerAction, RowAction};
    if !scene.starts_with("layers-symbol") {
        return;
    }
    // a second row above the drawings', a red stroke on it
    session.add_layer();
    session.set_colour(0xE5_43_2B);
    for (i, phase) in [Phase::Down, Phase::Move, Phase::Up].into_iter().enumerate() {
        let t = i as f32 / 2.0;
        session.pointer(PointerEvent {
            id: 1,
            phase,
            kind: PointerKind::Pen,
            x: pw * (0.3 + 0.1 * t),
            y: ph * (0.3 + 0.12 * t),
            pressure: 1.0,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: 0.0,
        });
    }
    session.select_layer(1);
    session.go_to_frame(4);
    if scene == "layers-symbol-rows" {
        session.row_action(1, RowAction::CreateSymbol);
        return;
    }
    session.drawing_action(DrawingAction::CreateSymbol);
    match scene {
        "layers-symbol-menu" => state.layer_menu = Some((0, 175.0)),
        "layers-symbol-properties" => {
            state.properties_open = true;
            state.layers_open = false;
        }
        "layers-symbol-edit" => {
            session.layer_action(0, LayerAction::EditClip);
            state.layers_open = false;
        }
        _ => {}
    }
}

/// The Library: `library` (empty: the project has no clips of its own), and with the drawn row
/// made a symbol "Walk" by the row menu's Create Symbol: `library-clips` (its cell), `library-list`
/// (as a list), `library-add` (the "+" menu), `library-view` (the view popover), `library-new-clip`
/// (the New Animation Clip sheet), `library-select` (select mode, the clip checked, the bar),
/// `library-insert` (the clip tapped on frame 2: a new row "Walk" above, its drawing from frame 2 to
/// 5, the sheet closed), `library-edit` (Create Animation Clip: the new clip open, the breadcrumb
/// back), `library-folders` (a new folder "Cycles" beside the clip, then a second one being named),
/// `library-folder-open` (the clip dragged into "Cycles", then the folder opened: its name with the
/// back chevron), `library-folders-list` (the folders as a list) and `library-imported` (Import from
/// Files given a picture and a text file by the test picker: a clip "Disc" beside "Walk", the alert
/// telling of the text file).
fn library_scene(session: &Session, state: &mut UiState, scene: &str) {
    use tooncraft_core::{RowAction, ViewMode};
    if !scene.starts_with("library") {
        return;
    }
    if scene != "library" {
        session.rename_layer(0, "Walk".to_owned());
        session.row_action(0, RowAction::CreateSymbol);
    }
    state.clip_library.open(session);
    state.popover = Some(crate::ui::Popover::Library);
    let walk = session.clip_library().items.first().map(|i| i.id);
    match scene {
        "library-list" => session.set_library_view(ViewMode::List),
        "library-add" => state.clip_library.show_add_menu(),
        "library-view" => state.clip_library.show_view_popover(),
        "library-new-clip" => state.clip_library.open_form(session),
        "library-select" => {
            if let Some(id) = walk {
                session.library_long_press(id);
            }
        }
        "library-insert" => {
            session.go_to_frame(2);
            if walk.is_some_and(|id| session.library_tap(id)) {
                state.popover = None;
            }
        }
        "library-edit" if session.create_animation_clip(session.animation_clip_config()) => state.popover = None,
        "library-folders" | "library-folder-open" | "library-folders-list" => {
            if let Some(f) = session.add_library_folder() {
                session.rename_clip(f, "Cycles".to_owned());
                if scene == "library-folder-open" {
                    if let Some(id) = walk {
                        session.library_drag_start(id);
                        session.library_drop(tooncraft_core::LibraryDropTarget::Item { id: f });
                    }
                    session.library_tap(f);
                } else {
                    state.clip_library.rename_new_folder(session);
                }
            }
            if scene == "library-folders-list" {
                session.set_library_view(ViewMode::List);
            }
        }
        "library-imported" => {
            state.clip_library.picker = Some(sample_pictures);
            state.clip_library.import(session, false);
            // the import runs on its own: what it did, once over
            let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while session.importing() && std::time::Instant::now() < until {
                if let Some(report) = session.import_done() {
                    crate::media::imported(state, report);
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        _ => {}
    }
}

/// The test picker of `library-imported`: a picture (a green disc on clear) and a file the Library
/// can't take.
fn sample_pictures(_photos: bool) -> Vec<tooncraft_core::ImportPath> {
    let (w, h) = (96u32, 64u32);
    let mut disc = vec![0u8; (w * h * 4) as usize];
    for (i, px) in disc.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i as u32 % w) as f32 - 48.0, (i as u32 / w) as f32 - 32.0);
        if x * x + y * y < 26.0 * 26.0 {
            *px = [40, 170, 60, 255];
        }
    }
    let mut png = Vec::new();
    {
        let mut enc = ::png::Encoder::new(&mut png, w, h);
        enc.set_color(::png::ColorType::Rgba);
        if let Ok(mut writer) = enc.write_header() {
            let _ = writer.write_image_data(&disc);
        }
    }
    let dir = std::env::temp_dir().join(format!("tooncraft-snapshot-import-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let mut files = Vec::new();
    for (name, bytes) in [("Disc.png", png), ("Notes.txt", b"words".to_vec())] {
        let path = dir.join(name);
        if std::fs::write(&path, bytes).is_ok() {
            files.push(crate::media::import_path(&path));
        }
    }
    files
}

/// Rows and layers copied and pasted: `layers-paste` (the top layer copied by its menu and pasted
/// above the layer under it: three layers, the copy selected, the transform tool's box round it),
/// `layers-paste-menu` (the top layer copied, its menu offering Paste Above), `layers-paste-empty`
/// (the top layer copied, then an empty frame: the empty list's Paste), `rowmenu-paste` (the row
/// copied, its menu offering Paste Above) and `timeline-paste-rows` (the row copied and pasted
/// above itself: two rows alike, the copy selected). `h`: the screen's height in interface units.
fn rows_and_layers_clipboard_scene(session: &Session, state: &mut UiState, scene: &str, h: f32) {
    use tooncraft_core::{LayerAction, RowAction};
    match scene {
        "layers-paste" => {
            session.layer_action(0, LayerAction::Copy);
            session.select_drawing_layer(1);
            session.layer_action(1, LayerAction::PasteAbove);
        }
        "layers-paste-menu" => {
            session.layer_action(0, LayerAction::Copy);
            state.layer_menu = Some((0, 175.0));
        }
        "layers-paste-empty" => {
            session.layer_action(0, LayerAction::Copy);
            session.go_to_frame(8);
            state.paste_menu = Some(egui::pos2(544.0, 175.0));
        }
        "rowmenu-paste" => {
            session.row_action(0, RowAction::Copy);
            state.popover = Some(crate::ui::Popover::RowMenu);
            state.menu_row = 0;
            state.popover_anchor = egui::pos2(110.0, h - tooncraft_core::chrome::timeline_height(2, true) + 80.0);
        }
        "timeline-paste-rows" => {
            session.row_action(0, RowAction::Copy);
            session.row_action(0, RowAction::PasteAbove);
        }
        _ => {}
    }
}

/// Layers and rows turned into pixels and merged: `layers-rasterize` (the vector pen's line, as
/// `layers-vector`, made a pixel layer by its menu's Rasterize: its badge a pixel grid),
/// `layers-rasterize-menu` (that line's menu: Rasterize, Merge Down, Merge All Visible),
/// `layers-merge-all` (the top layer's Merge All Visible: a third layer under it, of both strokes,
/// selected) and `timeline-rasterize` (the row's four drawings drawn onto a new row above it, one
/// a frame, the row hidden).
fn flatten_scene(session: &Session, state: &mut UiState, scene: &str) {
    use tooncraft_core::{LayerAction, RowAction};
    match scene {
        "layers-rasterize" => {
            session.layer_action(0, LayerAction::Rasterize);
        }
        "layers-rasterize-menu" => state.layer_menu = Some((0, 175.0)),
        "layers-merge-all" => {
            session.layer_action(0, LayerAction::MergeAllVisible);
        }
        "timeline-rasterize" => {
            session.row_action(0, RowAction::Rasterize);
            while session.importing() {
                session.import_done();
            }
        }
        _ => {}
    }
}

/// Rows dragged to a new place: `layers-drag` (a third layer, the top one, dragged down over the
/// second's lower part: the rows making room under the second, its picture under the pointer),
/// `layers-lift` (the top layer held still: grown in its place) and `timeline-drag` (three rows,
/// the top one dragged the same way in the timeline's layer column). Groups: `layers-group` (an open
/// group holding a stroked layer and a folded group, over two layers) and `timeline-group` (a group
/// of rows holding a stroked row, over the first row; `timeline-group-fx` with a drop shadow on the
/// group). Several selected: `layers-several` (two of
/// three layers stroked, the second swiped in beside the top one, the transform tool's box round
/// both), `layers-swipe` (the second row swiped part way right), `layers-drag-several` (the two
/// dragged together, the count on their picture) and `timeline-several` (a second row swiped in
/// beside the top one, the box round both rows' strokes).
fn reorder_scene(session: &Session, scene: &str, (pw, ph): (f32, f32)) {
    use tooncraft_core::LayerList;
    use tooncraft_core::chrome::{LAYER_COLUMN, PANEL_ROW, PANEL_WIDTH, TIMELINE_ROW};
    let stroke = |x0: f32, y0: f32, x1: f32, y1: f32| {
        for (i, phase) in [Phase::Down, Phase::Move, Phase::Up].into_iter().enumerate() {
            let t = i as f32 / 2.0;
            session.pointer(PointerEvent {
                id: 1,
                phase,
                kind: PointerKind::Pen,
                x: pw * (x0 + (x1 - x0) * t),
                y: ph * (y0 + (y1 - y0) * t),
                pressure: 0.8,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time: 0.0,
            });
        }
    };
    let (list, width) = match scene {
        "layers-group" => {
            session.add_drawing_layer();
            stroke(0.3, 0.55, 0.7, 0.5);
            session.add_layer_group();
            session.add_layer_group();
            session.set_group_collapsed(LayerList::DrawingLayers, 1, true);
            session.select_drawing_layer(0);
            session.add_drawing_layer();
            stroke(0.25, 0.4, 0.75, 0.62);
            return;
        }
        "timeline-group" | "timeline-group-fx" => {
            session.add_row_group();
            session.add_layer();
            stroke(0.3, 0.45, 0.7, 0.6);
            if scene == "timeline-group-fx" {
                // the group chosen, a drop shadow added to it: under what it holds, laid with it
                session.select_layer(0);
                let groups = session.effect_groups(true);
                let shadow = groups.iter().flat_map(|g| &g.items).find(|i| i.name == "Drop Shadow");
                if let Some(item) = shadow {
                    session.add_effect(true, item.kind);
                }
            }
            return;
        }
        "layers-drag" | "layers-lift" => {
            session.add_drawing_layer();
            stroke(0.3, 0.55, 0.7, 0.5);
            (LayerList::DrawingLayers, PANEL_WIDTH)
        }
        "timeline-drag" => {
            for y in [0.5, 0.56] {
                session.add_layer();
                stroke(0.3, y, 0.7, y - 0.04);
            }
            (LayerList::Rows, LAYER_COLUMN)
        }
        "layers-several" | "layers-swipe" | "layers-drag-several" => {
            let list = LayerList::DrawingLayers;
            session.add_drawing_layer();
            stroke(0.3, 0.55, 0.7, 0.5);
            session.add_drawing_layer();
            stroke(0.25, 0.4, 0.6, 0.45);
            let second = PANEL_ROW * 1.5;
            if scene == "layers-swipe" {
                session.list_press(list, 1, 120.0, second, PANEL_WIDTH, 400.0, 0.0, 1.8);
                session.list_move(156.0, second + 1.0, 1.85);
                return;
            }
            session.list_press(list, 1, 120.0, second, PANEL_WIDTH, 400.0, 0.0, 0.0);
            session.list_move(150.0, second, 0.05);
            session.list_release(0.1);
            session.list_drag(1.0);
            if scene == "layers-several" {
                session.tap_tool(tooncraft_core::Tool::Pointer);
                return;
            }
            session.list_press(list, 0, 120.0, PANEL_ROW / 2.0, PANEL_WIDTH, 400.0, 0.0, 1.0);
            session.list_move(120.0, PANEL_ROW / 2.0, 1.6);
            session.list_move(150.0, 2.0 * PANEL_ROW + 33.0, 1.7);
            return;
        }
        "timeline-select" | "timeline-drawings" | "timeline-move" | "timeline-move-refused" => {
            use tooncraft_core::chrome::{FRAME_WIDTH, frame_x};
            // a second row over the first, drawn on frames 1 to 3
            session.add_layer();
            session.go_to_frame(1);
            for k in 0..3 {
                stroke(0.3 + 0.05 * k as f32, 0.42, 0.5 + 0.05 * k as f32, 0.38);
                if k < 2 {
                    session.add_drawing();
                }
            }
            let window =
                tooncraft_core::GridWindow { left: 0.0, width: pw / 2.0 - LAYER_COLUMN, height: 3.0 * TIMELINE_ROW };
            let at = |row: f32, frame: u32, across: f32| {
                (frame_x(frame, FRAME_WIDTH, 0.0) + across, row * TIMELINE_ROW + 10.0)
            };
            if scene == "timeline-move" || scene == "timeline-move-refused" {
                // the lower row's last drawing held, then dragged onto its second frame (or below
                // the rows)
                let (x, y) = at(1.0, 4, 10.0);
                session.grid_press(x, y, FRAME_WIDTH, window, 0.0);
                session.grid_move(x + 1.0, y, 0.6);
                let (tx, ty) = if scene == "timeline-move" { at(1.0, 2, 20.0) } else { (x - 120.0, 170.0) };
                session.grid_move(tx, ty, 1.0);
                return;
            }
            // Select Multiple, then a drag from the top row's second frame to the lower row's fourth
            session.drawing_action(tooncraft_core::DrawingAction::SelectMultiple);
            let (x, y) = at(0.0, 2, 10.0);
            session.grid_press(x, y, FRAME_WIDTH, window, 0.0);
            let (tx, ty) = at(1.0, 4, 30.0);
            session.grid_move(tx, ty + 25.0, 0.1);
            if scene == "timeline-drawings" {
                session.grid_release(0.2);
            }
            return;
        }
        "timeline-several" => {
            session.add_layer();
            stroke(0.25, 0.42, 0.5, 0.38);
            let second = TIMELINE_ROW * 1.5;
            session.list_press(LayerList::Rows, 1, 100.0, second, LAYER_COLUMN, 300.0, 0.0, 0.0);
            session.list_move(130.0, second, 0.05);
            session.list_release(0.1);
            session.list_drag(1.0);
            session.tap_tool(tooncraft_core::Tool::Pointer);
            return;
        }
        _ => return,
    };
    // the top row pressed at its middle; the frames are drawn at 2 and 3 seconds
    let middle = PANEL_ROW / 2.0;
    if scene == "layers-lift" {
        session.list_press(list, 0, 120.0, middle, width, 400.0, 0.0, 1.2);
        session.list_move(120.0, middle, 1.8);
        return;
    }
    session.list_press(list, 0, 120.0, middle, width, 400.0, 0.0, 0.0);
    session.list_move(120.0, middle, 0.6);
    session.list_move(140.0, 2.0 * PANEL_ROW + 33.0, 0.7);
}

/// The selection tool's scenes over a stroke: `selection-tool` (a rectangle selected, a lasso
/// being drawn round part of the stroke with its close handle, the More menu open) and
/// `selection-soft` (the rectangle given a 40-pixel soft edge, its popover open). `size`: the
/// picture's pixels.
fn selection_scene(session: &Session, state: &mut UiState, scene: &str, w: f32, size: (f32, f32)) {
    use tooncraft_core::{SelectionMode, Tool};
    if scene != "selection-tool" && scene != "selection-soft" {
        return;
    }
    let (pw, ph) = size;
    // a tenth of a second between events (the tool takes at most 60 points a second)
    let clock = std::cell::Cell::new(0.0f64);
    let pen = |phase, x: f32, y: f32| {
        // the brush's stroke all at once (its size follows the pen's speed), the areas over time
        if session.tool_state().tool == Tool::Selection {
            clock.set(clock.get() + 0.1);
        }
        session.pointer(PointerEvent {
            id: 1,
            phase,
            kind: PointerKind::Pen,
            x: pw * x,
            y: ph * y,
            pressure: 0.8,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: clock.get(),
        });
    };
    let stroke = |points: &[(f32, f32)]| {
        for (i, &(x, y)) in points.iter().enumerate() {
            let phase = match i {
                0 => Phase::Down,
                _ if i + 1 == points.len() => Phase::Up,
                _ => Phase::Move,
            };
            pen(phase, x, y);
        }
    };
    // (where the page is both before and after the timeline opens)
    stroke(&[(0.3, 0.43), (0.38, 0.46), (0.46, 0.44), (0.55, 0.42)]);
    session.tap_tool(Tool::Selection);
    session.set_selection_mode(SelectionMode::Rectangle);
    stroke(&[(0.25, 0.38), (0.4, 0.45), (0.45, 0.5)]);
    if scene == "selection-soft" {
        session.set_soft_edge(40.0);
        state.popover = Some(crate::ui::Popover::SoftEdge);
        return;
    }
    session.set_selection_mode(SelectionMode::Freehand);
    stroke(&[(0.42, 0.4), (0.5, 0.38), (0.62, 0.41), (0.66, 0.46)]);
    stroke(&[(0.6, 0.52), (0.5, 0.5)]);
    let lefts = tooncraft_core::chrome::selection_option_lefts(w);
    if let Some(x) = lefts.get(4) {
        state.popover = Some(crate::ui::Popover::SelectionMore);
        state.popover_anchor = egui::pos2(x + 30.0, tooncraft_core::chrome::TOP_BAR / 2.0 + 20.0);
    }
}

/// Text layers' scenes: `properties-text` and `layers-text`, a tap with the text tool putting in
/// a new text layer, its Properties (the Font, Style, Layout and Trim cards) or the Layers panel
/// (its badge) open. `text-typed`: two lines typed into it through the keyboard's events (the
/// box, its handles and the caret); `text-select`: the same, the word "side" selected by two taps
/// and a later tap on it opening the edit menu; `text-compose`: an input method composing the
/// second word (marked); `text-colour`: the colour picked while the text tool is in hand colouring
/// the text (and the colour button) red before it is typed. Returns the keyboard's events for the
/// next frame. `size`: the picture's pixels.
fn text_scene(session: &Session, scene: &str, size: (f32, f32)) -> Vec<egui::Event> {
    let typing = ["text-typed", "text-select", "text-compose", "text-colour"].contains(&scene);
    if scene != "properties-text" && scene != "layers-text" && !typing {
        return Vec::new();
    }
    session.tap_tool(tooncraft_core::Tool::Text);
    if typing {
        session.set_colour(0x2B_7B_E5);
    }
    for phase in [Phase::Down, Phase::Up] {
        session.pointer(PointerEvent {
            id: 1,
            phase,
            kind: PointerKind::Pen,
            x: size.0 * 0.3,
            y: size.1 * 0.4,
            pressure: 1.0,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: 0.0,
        });
    }
    // the colour button now the new text's
    if scene == "text-colour" {
        session.set_colour(0xE5_43_2B);
    }
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    match scene {
        "text-typed" | "text-select" | "text-colour" => vec![
            egui::Event::Text("Sunny side".into()),
            key(egui::Key::Enter),
            egui::Event::Text("up!".into()),
            key(egui::Key::Backspace),
        ],
        "text-compose" => vec![
            egui::Event::Text("Sunny ".into()),
            egui::Event::Ime(egui::ImeEvent::Preedit { text: "side".into(), active_range_chars: None }),
        ],
        _ => Vec::new(),
    }
}

/// `properties-typeface`: a new text layer's Typeface list pushed over the Properties panel, two
/// sample families imported into a Fonts folder of the scene's own (our Inter's bold and medium
/// faces under other names) beside Inter, "System Font" and the layer's own Helvetica, each row's
/// name in its own font (the system's fonts left out, so the picture is the same everywhere).
fn typeface_scene(session: &Session, state: &mut UiState, scene: &str, size: (f32, f32)) {
    if scene != "properties-typeface" {
        return;
    }
    text_scene(session, "properties-text", size);
    // kept while the scene is drawn (the rows read the files), the same folder each time
    let dir = std::env::temp_dir().join("tooncraft-snapshot-fonts");
    let _ = std::fs::remove_dir_all(&dir);
    session.set_font_folder(dir.to_string_lossy().into_owned());
    let sample = |face: usize, family: &str, postscript: &str| tooncraft_core::ImportFile {
        name: format!("{postscript}.ttf"),
        bytes: tooncraft_core::sample_font(face, family, postscript).unwrap_or_default(),
    };
    session.import_fonts(vec![
        sample(3, "Sample Heavy", "SampleHeavy-Regular"),
        sample(1, "Sample Medium", "SampleMedium-Regular"),
    ]);
    state.typeface_page = true;
}

/// Two taps on the word "side" of the typed text, then a later one on it: the word selected and
/// the edit menu opened over it. `scale`: pixels per interface unit.
fn tap_text_selection(session: &Session, scale: f32) {
    let Some(g) = session.text_gizmo(false) else { return };
    let (Some(a), Some(c)) = (g.frame.first(), g.frame.get(2)) else { return };
    // "Sunny side" is the wider line, on top: its last word near its right end
    let (x, y) = ((a.x + 0.8 * (c.x - a.x)) * scale, (a.y + 0.25 * (c.y - a.y)) * scale);
    for time in [10.0, 10.1, 11.0] {
        for phase in [Phase::Down, Phase::Up] {
            session.pointer(PointerEvent {
                id: 1,
                phase,
                kind: PointerKind::Pen,
                x,
                y,
                pressure: 1.0,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time,
            });
        }
    }
}

/// The path tool's scenes: `path-add-shape` (the tool picked and tapped again: Add Shape open
/// beside it) and `path-shape` (a red star put in, the transform tool's box round it).
/// `path-tool`, `path-menu`, `path-modes`: three points drawn freehand (a tap, a drag pulling the
/// second's handles, a drag), the last selected with its knobs; then its menu open (a second tap
/// on it), or the mode list open; `path-rect`: a rectangle dragged in Rectangle mode. `size`: the
/// picture's pixels.
fn path_scene(session: &Session, state: &mut UiState, scene: &str, w: f32, size: (f32, f32)) {
    use tooncraft_core::{PathMode, ShapePreset, Tool, chrome};
    let (pw, ph) = size;
    let pen = |phase, x: f32, y: f32| {
        session.pointer(PointerEvent {
            id: 1,
            phase,
            kind: PointerKind::Pen,
            x: pw * x,
            y: ph * y,
            pressure: 1.0,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: 0.0,
        });
    };
    let drag = |points: &[(f32, f32)]| {
        for (i, &(x, y)) in points.iter().enumerate() {
            let phase = match i {
                0 => Phase::Down,
                _ if i + 1 == points.len() => Phase::Up,
                _ => Phase::Move,
            };
            pen(phase, x, y);
        }
    };
    match scene {
        "path-add-shape" => {
            session.tap_tool(Tool::Path);
            session.tap_tool(Tool::Path);
            state.popover = Some(crate::ui::Popover::AddShape);
            state.popover_anchor = egui::pos2(chrome::SIDE_BAR / 2.0, chrome::TOP_BAR + 8.5 * chrome::BUTTON);
        }
        "path-shape" => {
            session.set_colour(0xE5_43_2B);
            session.add_shape(ShapePreset::Star);
        }
        // the star put in red (Add Shape picks the transform tool), then a blue picked: the colour
        // button bound to the star, its fill blue (its stroke clear), the brush's red kept
        "transform-path-colour" => {
            session.set_colour(0xE5_43_2B);
            session.add_shape(ShapePreset::Star);
            session.set_colour(0x2B_7B_E5);
        }
        "path-tool" | "path-menu" | "path-modes" => {
            session.set_colour(0x2B_7B_E5);
            session.tap_tool(Tool::Path);
            // (the page sits lower while the scene is set up than in the picture)
            pen(Phase::Down, 0.3, 0.52);
            pen(Phase::Up, 0.3, 0.52);
            drag(&[(0.5, 0.44), (0.55, 0.46), (0.6, 0.48)]);
            drag(&[(0.68, 0.56), (0.7, 0.59), (0.72, 0.62)]);
            if scene == "path-menu" {
                pen(Phase::Down, 0.68, 0.56);
                pen(Phase::Up, 0.68, 0.56);
            }
            if scene == "path-modes" {
                let lefts = chrome::path_option_lefts(w);
                if let Some(x) = lefts.get(1) {
                    state.popover = Some(crate::ui::Popover::PathMode);
                    state.popover_anchor = egui::pos2(x + 30.0, chrome::TOP_BAR / 2.0 + 20.0);
                }
            }
        }
        "path-rect" => {
            session.set_colour(0xE5_43_2B);
            session.tap_tool(Tool::Path);
            session.set_path_mode(PathMode::Rectangle);
            drag(&[(0.35, 0.44), (0.5, 0.5), (0.6, 0.56)]);
        }
        _ => {}
    }
}

/// The drawing guides' scenes over a stroke: `guides` (Edit Guides open on the grid, its handles
/// shown), `guides-<kind>` (the page on that kind: `isometric`, `perspective`, `ellipse`,
/// `rectangle`, `symmetry`, the symmetry's a Quadrant), each with a stroke drawn after,
/// `guides-ruler` (the ruler on and the page open: the guides stay off, the ruler's turning handle
/// and stem show; a stroke started by its lower edge keeps to it).
fn guides_scene(session: &Session, state: &mut UiState, scene: &str, (pw, ph): (f32, f32)) {
    let Some(rest) = scene.strip_prefix("guides") else { return };
    use tooncraft_core::editor::EffectControl as C;
    let card = tooncraft_core::editor::guides::GUIDES_CARD;
    let pen = |phase, x: f32, y: f32| {
        session.pointer(PointerEvent {
            id: 1,
            phase,
            kind: PointerKind::Pen,
            x: pw * x,
            y: ph * y,
            pressure: 0.8,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: 0.0,
        });
    };
    let kinds = ["", "-isometric", "-perspective", "-ellipse", "-rectangle", "-symmetry"];
    if rest == "-ruler" {
        session.toggle_ruler();
        session.edit_guides();
        state.properties_open = true;
    } else if let Some(k) = kinds.iter().position(|k| *k == rest) {
        session.edit_guides();
        session.choose_effect_option(true, card, C::GuideType, k as u32);
        if rest == "-symmetry" {
            session.choose_effect_option(true, card, C::GuideSymmetryMode, 1);
        }
        state.properties_open = true;
    } else {
        return;
    }
    // a wavy stroke on the page's upper left (placed on the canvas, as the view shows it now):
    // held level by the grid, kept to the ruler's lower edge, repeated by the symmetry
    let m = session.view_map();
    let [a, b, c, d, e, f] = m.as_slice() else { return };
    for (i, phase) in [Phase::Down, Phase::Move, Phase::Move, Phase::Move, Phase::Up].into_iter().enumerate() {
        let t = i as f32 / 4.0;
        let (x, y) = (300.0 + 500.0 * t, 90.0 + 40.0 * (t * std::f32::consts::PI * 2.0).sin());
        pen(phase, (a * x + c * y + e) / pw, (b * x + d * y + f) / ph);
    }
}

/// Liquify's scenes over a grid of brush strokes: `liquify` (the smudge tool liquifying, its
/// button lit and labelled; a push across the middle, a twirl held to the right, a pinch held at
/// the left), `liquify-popover` (the same with its popover open on Twirl Right), `liquify-off`
/// (the smudge tool on the grid, its button shown and not lit).
fn liquify_scene(session: &Session, state: &mut UiState, scene: &str, (pw, ph): (f32, f32)) {
    if !scene.starts_with("liquify") {
        return;
    }
    let size = session.canvas_size();
    let (cw, ch) = (size.width as f32, size.height as f32);
    let clock = std::cell::Cell::new(0.0f64);
    // a pen at canvas point (x, y), a frame of the display after the last
    let pen = |phase, x: f32, y: f32| {
        let m = session.view_map();
        let [a, b, c, d, e, f] = m.as_slice() else { return };
        clock.set(clock.get() + 0.02);
        session.pointer(PointerEvent {
            id: 1,
            phase,
            kind: PointerKind::Pen,
            x: a * x + c * y + e,
            y: b * x + d * y + f,
            pressure: 1.0,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: clock.get(),
        });
    };
    let line = |from: (f32, f32), to: (f32, f32), steps: usize| {
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let phase = if i == 0 {
                Phase::Down
            } else if i == steps {
                Phase::Up
            } else {
                Phase::Move
            };
            pen(phase, from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
        }
    };
    // the grid: seven lines each way
    session.tap_tool(tooncraft_core::Tool::Brush);
    session.set_brush_size(0.02);
    for k in 1..8 {
        let t = k as f32 / 8.0;
        line((cw * 0.05, ch * t), (cw * 0.95, ch * t), 8);
        line((cw * t, ch * 0.05), (cw * t, ch * 0.95), 8);
    }
    session.tap_tool(tooncraft_core::Tool::Smudge);
    state.labels = true;
    if scene == "liquify-off" {
        return;
    }
    session.toggle_liquify();
    // a brush 308 pixels across
    session.set_brush_size(0.6);
    // a push across the middle
    line((cw * 0.2, ch * 0.5), (cw * 0.5, ch * 0.45), 12);
    // a twirl and a pinch, each held still for half a second
    for (mode, at) in [(1, (cw * 0.72, ch * 0.4)), (3, (cw * 0.3, ch * 0.72))] {
        session.set_liquify_mode(mode);
        pen(Phase::Down, at.0, at.1);
        for _ in 0..40 {
            pen(Phase::Move, at.0, at.1);
        }
        pen(Phase::Up, at.0, at.1);
    }
    session.set_liquify_mode(1);
    if scene == "liquify-popover" {
        state.popover = Some(crate::ui::Popover::Liquify);
        // the smudge tool's button: the fifth in the tool bar
        state.popover_anchor = egui::pos2(25.0, tooncraft_core::chrome::TOP_BAR + 4.5 * 50.0);
    }
    let _ = (pw, ph);
}

/// The camera's scenes over a stroke: `camera` (Add Layer's Camera, scaled to 0.6 and turned by
/// its Transform card, Always Enabled on so the outside shows darkened; the Properties panel open
/// with its cards, keyframe mode showing its rows, the transform tool's box on it), `camera-menu`
/// (the "+" menu, its Camera item gone once the scene has one: so shown before adding),
/// `camera-effects` (the stroke's row given a Parallax at half depth, the camera a Noise: its Effects,
/// Transform, Resolution, Outside Darkening and Parallax cards).
fn camera_scene(session: &Session, state: &mut UiState, scene: &str, h: f32, (pw, ph): (f32, f32)) {
    if !scene.starts_with("camera") {
        return;
    }
    let pen = |phase, x: f32, y: f32| {
        session.pointer(PointerEvent {
            id: 1,
            phase,
            kind: PointerKind::Pen,
            x: pw * x,
            y: ph * y,
            pressure: 0.8,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: 0.0,
        });
    };
    for (i, phase) in [Phase::Down, Phase::Move, Phase::Move, Phase::Move, Phase::Up].into_iter().enumerate() {
        let t = i as f32 / 4.0;
        pen(phase, 0.25 + 0.3 * t, 0.3 + 0.12 * (t * std::f32::consts::PI * 2.0).sin());
    }
    if scene == "camera-menu" {
        state.popover = Some(crate::ui::Popover::AddRowMenu);
        state.popover_anchor = egui::pos2(22.0, h - tooncraft_core::chrome::TIMELINE_BOTTOM);
        return;
    }
    session.row_add(tooncraft_core::RowAddItem::Camera);
    session.tap_tool(tooncraft_core::Tool::Pointer);
    session.set_transform_field(tooncraft_core::TransformField::ScaleX, 0.6);
    session.set_transform_field(tooncraft_core::TransformField::ScaleY, 0.6);
    session.set_transform_field(tooncraft_core::TransformField::Rotation, 8.0);
    if let Some(card) = session.camera_cards().get(1) {
        session.set_effect_flag(true, card.id, tooncraft_core::editor::EffectControl::CameraAlwaysDarken, true);
    }
    if scene == "camera-effects" {
        // the stroke's row at half depth, the camera with a Noise (chosen): its Effects card of one,
        // its page listing the three modifiers it takes, the Parallax card under its others
        let add = |name: &str| {
            let kind = session.effect_groups(true).iter().flat_map(|g| g.items.clone()).find(|i| i.name == name);
            if let Some(item) = kind {
                session.add_effect(true, item.kind);
            }
        };
        session.select_layer(1);
        add("Parallax");
        if let Some(e) = session.effects(true).first() {
            session.set_effect_number(true, e.id, tooncraft_core::editor::EffectControl::Depth, 0.5);
        }
        session.select_layer(0);
        add("Noise");
        state.properties_open = true;
        return;
    }
    session.set_keyframe_mode(true);
    state.properties_open = true;
}

/// A pen line from `a` to `b` (shares of the picture's width and height `pw` × `ph`).
fn pen_line(session: &Session, a: (f32, f32), b: (f32, f32), (pw, ph): (f32, f32)) {
    for (i, phase) in [Phase::Down, Phase::Move, Phase::Move, Phase::Up].into_iter().enumerate() {
        let t = i as f32 / 3.0;
        session.pointer(PointerEvent {
            id: 1,
            phase,
            kind: PointerKind::Pen,
            x: pw * (a.0 + (b.0 - a.0) * t),
            y: ph * (a.1 + (b.1 - a.1) * t),
            pressure: 1.0,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: 0.0,
        });
    }
}

/// Frame markers and the Effects card's menu over a new project with a line drawn on frame 1, as
/// the captures were made (landscape): `markers-cursor` (the play cursor's menu on frame 1, no
/// marker yet); `markers-info-first` (Set Marker there: the scene's first marker, its info 20 lower
/// as the ruler grows); `markers-info` (that marker tapped: its info at the strip's top);
/// `markers` (markers on frame 1 "Walk cycle", 4 "Jump higher now" and 7–10 looped, the playhead on
/// 7); `markers-info-range` (the same, 7–10's info open); `markers-time` (the line made a symbol
/// whose clip has frames 1–3 and markers 5 "Far", 1 "Idle" and 2–4 "Wave" looped: the Time card
/// with Select From Markers, portrait); `markers-picker` (its picker page); `effect-menu` (a Gaussian
/// Blur on the layer, selected, its menu open), `effect-menu-header` (the card's header's menu, a
/// copied effect to paste), `effect-rename` (the effect renamed in place, "Soft" typed).
fn markers_scene(session: &Session, state: &mut UiState, scene: &str, (w, _h): (f32, f32), (pw, ph): (f32, f32)) {
    use tooncraft_core::editor::markers::{CursorAction, MarkerEdit};
    let markers = scene.starts_with("markers");
    let effects = scene.starts_with("effect-menu") || scene == "effect-rename";
    if !markers && !effects {
        return;
    }
    open_new_project(session);
    session.set_timeline_expanded(true);
    pen_line(session, (0.35, 0.27), (0.62, 0.51), (pw, ph));
    let one = |frame: u32, comment: &str| {
        session.go_to_frame(frame);
        let made = session.cursor_action(CursorAction::Marker);
        if let Some(i) = made
            && !comment.is_empty()
        {
            session.edit_marker(i, MarkerEdit::Comment { text: comment.into() });
        }
        made
    };
    match scene {
        "markers-cursor" => state.popover = Some(crate::ui::Popover::CursorMenu),
        "markers-info-first" | "markers-info" => {
            if let Some(i) = one(1, "") {
                crate::markers::open_info(state, i, scene == "markers-info-first");
            }
        }
        "markers" | "markers-info-range" => {
            one(1, "Walk cycle");
            one(4, "Jump higher now");
            if let Some(i) = one(7, "") {
                session.edit_marker(i, MarkerEdit::To { frame: 10 });
                session.edit_marker(i, MarkerEdit::Looped { on: true });
                if scene == "markers-info-range" {
                    crate::markers::open_info(state, i, false);
                }
            }
        }
        "markers-time" | "markers-picker" => {
            // the row's drawing made a symbol; in its clip lines on frames 2 and 3 and the markers
            session.row_action(0, tooncraft_core::RowAction::CreateSymbol);
            session.layer_action(0, tooncraft_core::LayerAction::EditClip);
            session.go_to_frame(2);
            pen_line(session, (0.49, 0.2), (0.49, 0.56), (pw, ph));
            session.go_to_frame(3);
            pen_line(session, (0.28, 0.4), (0.7, 0.4), (pw, ph));
            one(5, "Far");
            one(1, "Idle");
            if let Some(i) = one(2, "Wave") {
                session.edit_marker(i, MarkerEdit::To { frame: 4 });
                session.edit_marker(i, MarkerEdit::Looped { on: true });
            }
            session.leave_symbol();
            session.go_to_frame(1);
            session.select_drawing_layer(0);
            state.properties_open = true;
            state.markers.picker_page = scene == "markers-picker";
        }
        _ => {
            // the Effects card: a blur on the layer, selected
            state.properties_open = true;
            session.add_effect(false, 100);
            // its quick guide (shown the first time) out of the way
            session.quick_guide_skip();
            let id = session.effects(false).first().map(|e| e.id);
            session.select_effect(id);
            use tooncraft_core::chrome::{PANEL_WIDTH, SIDE_BAR, cards as k};
            let card_left = w - SIDE_BAR - PANEL_WIDTH + k::CARD_INSET;
            let card_top = k::first_card_top(tooncraft_core::chrome::TOP_BAR + 50.0 + 32.0);
            if scene == "effect-menu" {
                let at = egui::pos2(card_left, card_top + k::CARD_HEADER + k::EFFECT_ROW / 2.0);
                state.effect_menu = Some(crate::effects::EffectMenuAt { row: false, header: false, anchor: at });
            } else if scene == "effect-menu-header" {
                session.effect_action(false, tooncraft_core::editor::effect_menu::EffectAction::Copy);
                let at = egui::pos2(card_left + k::EFFECT_MENU_HEADER_X, card_top + k::CARD_HEADER / 2.0);
                state.effect_menu = Some(crate::effects::EffectMenuAt { row: false, header: true, anchor: at });
            } else if let Some(id) = id {
                state.effect_rename = Some((false, id, "Soft".into()));
            }
        }
    }
}

/// The Transform Hierarchy popover over a new project: `hierarchy-empty` (nothing in it yet, as it
/// first opens); `hierarchy` (a second row and a transform layer added, the transform layer a root
/// of the tree with "Layer 1" under it, the second row left in the first list; the transform row's
/// cell along the timeline's eight frames); `hierarchy-menu` (the transform row's cell tapped on
/// the current frame: its menu); `hierarchy-drag` (that popover, "Layer 2" held in the first list
/// and let go on the middle of the tree's "Transform": under it); `hierarchy-drag-out`
/// ("Transform" held in the tree and let go over the first list: out of the tree with "Layer 1").
/// Returns the pointer's frames, if any.
fn hierarchy_scene(session: &Session, state: &mut UiState, scene: &str, (w, h): (f32, f32)) -> Vec<Vec<egui::Event>> {
    use tooncraft_core::chrome::{
        FRAME_WIDTH, LAYER_COLUMN, TIMELINE_BOTTOM, TIMELINE_HEADER, TIMELINE_RULER, frame_x, timeline_height,
    };
    if !scene.starts_with("hierarchy") {
        return Vec::new();
    }
    open_new_project(session);
    session.set_timeline_expanded(true);
    if scene != "hierarchy-empty" {
        // eight frames long (a drawing held over them), so the transform row's cell shows past the
        // popover
        if session.timeline().rows.iter().all(|r| r.cells.is_empty()) {
            session.add_drawing();
        }
        for _ in 0..7 {
            session.extend_drawing();
        }
        session.row_add(tooncraft_core::RowAddItem::Layer);
        session.row_add(tooncraft_core::RowAddItem::TransformLayer);
        let lists = session.hierarchy_lists();
        let id = |name: &str| lists.all.iter().find(|r| r.name == name).map(|r| r.id);
        if let (Some(t), Some(l)) = (id("Transform"), id("Layer 1")) {
            session.hierarchy_drop(t, tooncraft_core::HierarchyDrop::Root);
            session.hierarchy_drop(l, tooncraft_core::HierarchyDrop::Into { id: t });
        }
    }
    if scene == "hierarchy-menu" {
        // the transform row is on top, selected, on frame 1: one tap there opens its menu
        let window = tooncraft_core::GridWindow { left: 0.0, width: w - LAYER_COLUMN, height: h };
        session.grid_press(frame_x(1, FRAME_WIDTH, 0.0) + 10.0, 10.0, FRAME_WIDTH, window, 0.0);
        if let Some(menu) = session.grid_release(0.05)
            && let Some(row) = menu.cell_menu
        {
            let rows = session.timeline().rows.len() as u32 + 1;
            let rows_top = h - timeline_height(rows, true) + TIMELINE_HEADER + TIMELINE_RULER;
            state.popover = Some(crate::ui::Popover::CellMenu);
            state.menu_row = row as usize;
            state.popover_anchor = egui::pos2(
                LAYER_COLUMN + frame_x(menu.frame, FRAME_WIDTH, 0.0) + (FRAME_WIDTH - 1.0) / 2.0,
                rows_top + menu.y,
            );
        }
        return Vec::new();
    }
    state.popover = Some(crate::ui::Popover::Hierarchy);
    // the popover's card over the hierarchy button (the bar not scrolled): a point on its first
    // list's or its tree's first row, or lower in the first list
    let z = tooncraft_core::hierarchy_sizes();
    let card = egui::pos2(264.0 + 22.0 - z.width / 2.0, h - TIMELINE_BOTTOM - 14.0 - z.height);
    let all = card + egui::vec2(z.all_width / 2.0, z.lists_top + z.row / 2.0);
    let tree = card + egui::vec2((z.all_width + z.width) / 2.0, z.lists_top + z.row / 2.0);
    let (from, to) = match scene {
        "hierarchy-drag" => (all, tree),
        "hierarchy-drag-out" => (tree, all + egui::vec2(0.0, 4.0 * z.row)),
        _ => return Vec::new(),
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    // the popover drawn twice first (a new card is only measured the first time, not shown or
    // pressed), then the press, held a second (lifted), moved, let go
    vec![
        Vec::new(),
        Vec::new(),
        vec![egui::Event::PointerMoved(from), button(from, true)],
        Vec::new(),
        vec![egui::Event::PointerMoved(from + (to - from) / 2.0)],
        vec![egui::Event::PointerMoved(to)],
        vec![button(to, false)],
    ]
}

/// The bone tool's scenes over a thick blue stroke: `bones` (a rig added, B1 and B2 laid along the
/// stroke in add mode, B2 on B1's tail, then B2 turned up in transform mode with keyframe mode on:
/// the stroke bent with it, B2's rows on top of the layer's), `bones-menu` (the selected B2 tapped:
/// its menu), `bones-rest` (effects hidden: the rig and the stroke at rest, the bar's back dimmed),
/// `bones-vector` (the same on a vector layer's stroke, its points bent).
fn bones_scene(session: &Session, scene: &str, (pw, ph): (f32, f32)) {
    if !scene.starts_with("bones") {
        return;
    }
    let pen = |phase, x: f32, y: f32| {
        session.pointer(PointerEvent {
            id: 1,
            phase,
            kind: PointerKind::Pen,
            x: pw * x,
            y: ph * y,
            pressure: 1.0,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: 0.0,
        });
    };
    let drag = |points: &[(f32, f32)]| {
        for (i, &(x, y)) in points.iter().enumerate() {
            let phase = match i {
                0 => Phase::Down,
                _ if i + 1 == points.len() => Phase::Up,
                _ => Phase::Move,
            };
            pen(phase, x, y);
        }
    };
    session.set_colour(0x2B_6C_E5);
    // `bones-vector`: the stroke the vector pen's, on a vector layer of its own (bent point by point)
    if scene == "bones-vector" {
        session.show_brush_collection(3);
        session.pick_brush(0);
    }
    session.set_brush_size(0.5);
    if scene == "bones-vector" {
        // a wave, so the pen's line has points along it to bend
        let wave: Vec<(f32, f32)> = (0..=16)
            .map(|k| {
                let t = k as f32 / 16.0;
                (0.25 + 0.5 * t, 0.42 + 0.025 * (t * std::f32::consts::PI * 4.0).sin())
            })
            .collect();
        drag(&wave);
    } else {
        drag(&[(0.25, 0.42), (0.4, 0.42), (0.55, 0.42), (0.75, 0.42)]);
    }
    session.set_keyframe_mode(true);
    // the Bones effect
    session.add_effect(false, 122);
    drag(&[(0.3, 0.42), (0.4, 0.42), (0.5, 0.42)]);
    drag(&[(0.505, 0.425), (0.6, 0.42), (0.7, 0.42)]);
    session.pick_bone_mode(tooncraft_core::BoneMode::Transform);
    drag(&[(0.68, 0.42), (0.65, 0.36), (0.62, 0.3)]);
    match scene {
        "bones-menu" => {
            pen(Phase::Down, 0.555, 0.365);
            pen(Phase::Up, 0.555, 0.365);
        }
        "bones-rest" => session.set_effects_enabled(false),
        _ => {}
    }
}

/// The rig's cards and pages, the Properties panel open: `properties-bones` (B1 to B3 laid in a
/// chain along a stroke, B3 selected, its rotation limits on and reaching for B2: the warning
/// naming B2, the Bone and Constraints cards, the hierarchy's row, Vector Skinning Mode),
/// `properties-bones-hierarchy` (the Bone Hierarchy page pushed: B1, B2 under it, B3 under B2 and
/// lit). Taller than the default to show every card.
fn bone_cards_scene(session: &Session, state: &mut UiState, scene: &str, (pw, ph): (f32, f32)) {
    use tooncraft_core::editor::EffectControl;
    let Some(rest) = scene.strip_prefix("properties-bones") else { return };
    let drag = |points: &[(f32, f32)]| {
        for (i, &(x, y)) in points.iter().enumerate() {
            let phase = match i {
                0 => Phase::Down,
                _ if i + 1 == points.len() => Phase::Up,
                _ => Phase::Move,
            };
            session.pointer(PointerEvent {
                id: 1,
                phase,
                kind: PointerKind::Pen,
                x: pw * x,
                y: ph * y,
                pressure: 1.0,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time: 0.0,
            });
        }
    };
    session.set_colour(0x2B_6C_E5);
    session.set_brush_size(0.5);
    drag(&[(0.16, 0.44), (0.28, 0.44), (0.4, 0.44), (0.5, 0.44)]);
    session.add_effect(false, 122);
    drag(&[(0.18, 0.44), (0.22, 0.44), (0.27, 0.44)]);
    drag(&[(0.272, 0.44), (0.32, 0.44), (0.36, 0.44)]);
    drag(&[(0.362, 0.44), (0.41, 0.44), (0.46, 0.44)]);
    let Some(id) = session.effects(false).first().map(|e| e.id) else { return };
    session.set_effect_flag(false, id, EffectControl::BoneRotationLimits, true);
    session.choose_effect_option(false, id, EffectControl::BoneIkTarget, 2);
    if rest == "-hierarchy" {
        state.bone_hierarchy_page = true;
    }
}

/// Binding layers to bones, a rig on the row over two strokes (one on Layer 1, one on Layer 2 above
/// it), B1 laid along the upper and B2 along the lower, B2 bound to Layer 2 and turned down (keyframe
/// mode on: only the lower stroke bends): `bindings` (the Properties panel's Bone Bindings page
/// pushed, B2 selected: the row and Layer 1 left alone, Layer 2 bound; the canvas outlining Layer
/// 2), `bindings-canvas` (B2's menu's Edit Bone Binding, then a tap on the upper stroke: only B2
/// shows, Layer 1 outlined as picked, Layer 2 as bound), `bindings-menu` (the upper stroke tapped
/// again: the binding menu).
fn bone_bindings_scene(session: &Session, state: &mut UiState, scene: &str, (pw, ph): (f32, f32)) {
    if !scene.starts_with("bindings") {
        return;
    }
    let pen = |phase, x: f32, y: f32| {
        session.pointer(PointerEvent {
            id: 1,
            phase,
            kind: PointerKind::Pen,
            x: pw * x,
            y: ph * y,
            pressure: 1.0,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: 0.0,
        });
    };
    let drag = |points: &[(f32, f32)]| {
        for (i, &(x, y)) in points.iter().enumerate() {
            let phase = match i {
                0 => Phase::Down,
                _ if i + 1 == points.len() => Phase::Up,
                _ => Phase::Move,
            };
            pen(phase, x, y);
        }
    };
    let tap = |x: f32, y: f32| {
        pen(Phase::Down, x, y);
        pen(Phase::Up, x, y);
    };
    session.set_colour(0x2B_6C_E5);
    session.set_brush_size(0.5);
    drag(&[(0.25, 0.42), (0.4, 0.42), (0.55, 0.42), (0.7, 0.42)]);
    session.add_drawing_layer();
    session.set_colour(0xE5_6C_2B);
    drag(&[(0.25, 0.56), (0.4, 0.56), (0.55, 0.56), (0.7, 0.56)]);
    session.set_keyframe_mode(true);
    // the rig on the row: B1 along the upper stroke, B2 along the lower
    session.add_effect(true, 122);
    drag(&[(0.28, 0.42), (0.45, 0.42), (0.66, 0.42)]);
    drag(&[(0.28, 0.56), (0.45, 0.56), (0.66, 0.56)]);
    // B2 bound to Layer 2 (through the page), then turned down
    session.open_bone_bindings();
    if let Some(row) = session.bone_bindings_page().and_then(|p| p.rows.into_iter().find(|r| r.name == "Layer 2")) {
        session.toggle_bone_binding(row.id);
    }
    session.close_bone_bindings();
    session.pick_bone_mode(tooncraft_core::BoneMode::Transform);
    drag(&[(0.64, 0.56), (0.62, 0.6), (0.6, 0.64)]);
    match scene {
        "bindings" => {
            state.properties_open = true;
            state.bone_bindings_page = true;
            session.open_bone_bindings();
        }
        _ => {
            // B2's menu, Edit Bone Binding, then the upper stroke picked
            tap(0.29, 0.56);
            session.transform_action(tooncraft_core::TransformAction::BoneEditBinding);
            tap(0.5, 0.42);
            if scene == "bindings-menu" {
                tap(0.5, 0.42);
            }
        }
    }
}

/// Keyframe mode's effect rows over a thick blue stroke: `effect-rows` (a Drop Shadow on the layer:
/// its rows under its kind's name, its Offset opened into Offset X and Y with a key on X, then the
/// layer's own under "Pixel Layer") and `effect-rows-menu` (the same, Offset X tapped again: its
/// menu, Collapse Property Group and Delete Keyframes).
fn effect_rows_scene(session: &Session, state: &mut UiState, scene: &str, h: f32, (pw, ph): (f32, f32)) {
    if scene != "effect-rows" && scene != "effect-rows-menu" {
        return;
    }
    session.set_colour(0x2B_6C_E5);
    session.set_brush_size(0.25);
    let points = [(0.3, 0.36), (0.43, 0.4), (0.57, 0.36), (0.7, 0.4)];
    for (i, &(x, y)) in points.iter().enumerate() {
        let phase = match i {
            0 => Phase::Down,
            3 => Phase::Up,
            _ => Phase::Move,
        };
        session.pointer(PointerEvent {
            id: 1,
            phase,
            kind: PointerKind::Pen,
            x: pw * x,
            y: ph * y,
            pressure: 1.0,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: 0.0,
        });
    }
    for _ in 0..5 {
        session.extend_drawing();
    }
    session.set_timeline_expanded(true);
    session.add_effect(false, 101);
    session.set_keyframe_mode(true);
    // the rows: Blur Radius, Color, Opacity, Offset (the shadow's), then the layer's own
    let Some(offset) = session.key_rows().iter().position(|r| r.label == "Offset") else { return };
    session.tap_key_row(offset as u32);
    session.tap_key_row(offset as u32);
    session.key_row_action(tooncraft_core::KeyRowAction::ExpandGroup);
    session.go_to_frame(4);
    session.add_keyframe();
    if scene == "effect-rows-menu" {
        session.tap_key_row(offset as u32);
        // under the selected row (the first, over the paper's), at the row's line
        let line = session.key_rows().get(offset).map_or(0, |r| r.line);
        let top = h - tooncraft_core::chrome::timeline_height_with_keys(2, session.key_lines(), true);
        state.popover = Some(crate::ui::Popover::KeyRowMenu);
        state.popover_anchor = egui::pos2(
            tooncraft_core::chrome::KEY_INSET + 110.0,
            top + tooncraft_core::chrome::TIMELINE_HEADER
                + tooncraft_core::chrome::TIMELINE_RULER
                + tooncraft_core::chrome::TIMELINE_ROW
                + line as f32 * tooncraft_core::chrome::KEY_ROW,
        );
    }
}

/// `keyframes-all`: Settings' Show Keyframes for set to All Layers over two rows: the lower with a
/// stroke held six frames, a Gaussian Blur on it and Opacity keyed on 2 and 5; the upper (selected)
/// with a stroke held four frames, Rotation keyed on 1 and 3. The lower row's Opacity selected by a
/// tap on its key on 5, then the upper row's Rotation swiped in beside it (selecting the upper row):
/// each row's block under it (the lower's with its effect's and its kind's headers), the paper's
/// Color under its own row, the timeline dragged 400 taller to show them; `keyframes-selected` the
/// same with The Selected Layer: the upper's alone. `h`: the screen's height in interface units.
fn keyframes_all_scene(session: &Session, scene: &str, h: f32, (pw, ph): (f32, f32)) {
    if scene != "keyframes-all" && scene != "keyframes-selected" {
        return;
    }
    let stroke = |y: f32| {
        for (i, phase) in [Phase::Down, Phase::Move, Phase::Up].into_iter().enumerate() {
            session.pointer(PointerEvent {
                id: 1,
                phase,
                kind: PointerKind::Pen,
                x: pw * (0.35 + 0.15 * i as f32),
                y: ph * y,
                pressure: 0.8,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time: 0.0,
            });
        }
    };
    session.set_timeline_expanded(true);
    stroke(0.36);
    for _ in 0..5 {
        session.extend_drawing();
    }
    session.add_effect(false, 100);
    // its quick guide (shown the first time) out of the way
    session.quick_guide_skip();
    session.settings_segment(
        tooncraft_core::SettingsControl::Pref { pref: tooncraft_core::Pref::KeyframesFor },
        u32::from(scene == "keyframes-all"),
    );
    session.set_keyframe_mode(true);
    let row_of = |block: u32, label: &str| {
        session.key_rows().iter().position(|r| r.block == block && r.label == label).map(|i| i as u32)
    };
    let Some(opacity) = row_of(0, "Opacity") else { return };
    session.pick_key_row(Some(opacity));
    for f in [2, 5] {
        session.go_to_frame(f);
        session.add_keyframe();
    }
    session.go_to_frame(1);
    session.add_layer();
    stroke(0.3);
    for _ in 0..3 {
        session.extend_drawing();
    }
    let Some(rotation) = row_of(0, "Rotation") else { return };
    session.pick_key_row(Some(rotation));
    for f in [1, 3] {
        session.go_to_frame(f);
        session.add_keyframe();
    }
    if scene == "keyframes-selected" {
        session.pick_key(rotation, 3);
        return;
    }
    // the lower row's key on 5 tapped (selecting that row), then the upper's Rotation swiped in
    let Some(opacity) = row_of(1, "Opacity") else { return };
    session.pick_key(opacity, 5);
    let Some(rotation) = row_of(0, "Rotation") else { return };
    session.key_label_press(rotation, 40.0, 10.0);
    session.key_label_move(52.0, 10.0, 0.1);
    session.key_label_move(90.0, 11.0, 0.2);
    session.key_label_release(0.3);
    // the label home again
    session.key_label_slide(5.0);
    // the timeline's header held and dragged 400 up
    let tl = session.timeline();
    let top =
        h - tooncraft_core::chrome::timeline_height_with_keys(tl.rows.len() as u32 + 1, session.key_lines(), true);
    // (on the header beside its buttons: a press on a button would be the button's)
    let x = 300.0;
    session.timeline_header_down(x, top + 25.0, top, h, 10.0, false);
    session.timeline_header_move(x, top + 25.0, 10.5);
    session.timeline_header_move(x, top - 375.0, 10.6);
    session.timeline_header_up(x, top - 375.0, 10.7);
}

/// The Warp and Mesh effects over a block of thick blue strokes: `warp` (a Warp effect added: the
/// transform tool in Warp mode, the point a third in and down dragged lower, the picture dragged
/// right from its middle, the bottom right corner pulled out), `warp-menu` (then a tap on the top left point: its depth menu),
/// `warp-bones` (the warp's points carried by a rig: B1 along the block, B2 on its tail turned
/// down, the Warp effect selected again), `mesh-add` (a Mesh effect added: nine points laid by
/// taps round the block, the layer shown without its effects), `mesh` (the middle point dragged in
/// transform mode: keyed, the picture bent), `mesh-cut` (a cut stroke across the top left of the
/// mesh: its triangles there cut away, the corner point gone), `mesh-bones` (the mesh's points
/// carried by the same rig as `warp-bones`), `perspective` (a Perspective effect: the top right
/// corner pulled in and down, the bottom side's handle pulled down: the quad and its eight handles)
/// and `perspective-keys` (the same keyed in keyframe mode: the timeline's Control Points row under
/// the effect's header, the layer's rows under its own).
fn warp_mesh_scene(session: &Session, scene: &str, w: f32, (pw, ph): (f32, f32)) {
    if !(scene.starts_with("warp") || scene.starts_with("mesh") || scene.starts_with("perspective")) {
        return;
    }
    let scale = pw / w;
    let pen = |phase, x: f32, y: f32| {
        session.pointer(PointerEvent {
            id: 1,
            phase,
            kind: PointerKind::Pen,
            x,
            y,
            pressure: 1.0,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: 0.0,
        });
    };
    // a drag through screen pixels
    let drag = |points: &[(f32, f32)]| {
        for (i, &(x, y)) in points.iter().enumerate() {
            let phase = match i {
                0 => Phase::Down,
                _ if i + 1 == points.len() => Phase::Up,
                _ => Phase::Move,
            };
            pen(phase, x, y);
        }
    };
    // shares of the screen, a little lower than they read: the page moves up once the timeline
    // opens below it
    let rel = |x: f32, y: f32| (pw * x, ph * (y + 0.07));
    let tap = |(x, y): (f32, f32)| {
        pen(Phase::Down, x, y);
        pen(Phase::Up, x, y);
    };
    session.set_colour(0x2B_6C_E5);
    session.set_brush_size(0.25);
    for k in 0..5 {
        let y = 0.36 + k as f32 * 0.03;
        drag(&[rel(0.3, y), rel(0.43, y), rel(0.57, y), rel(0.7, y)]);
    }
    // a rig over the block: B1 along its left half, B2 on its tail along the right, turned down
    let rig = |session: &Session| {
        session.set_keyframe_mode(true);
        session.add_effect(false, 122);
        drag(&[rel(0.3, 0.42), rel(0.4, 0.42), rel(0.5, 0.42)]);
        drag(&[rel(0.505, 0.42), rel(0.6, 0.42), rel(0.7, 0.42)]);
        session.pick_bone_mode(tooncraft_core::BoneMode::Transform);
        drag(&[rel(0.68, 0.42), rel(0.66, 0.47), rel(0.63, 0.52)]);
    };
    if scene.starts_with("perspective") {
        session.set_keyframe_mode(scene == "perspective-keys");
        session.add_effect(false, 121);
        let at =
            |k: usize| session.transform_gizmo().and_then(|g| g.handles.get(k).map(|p| (p.x * scale, p.y * scale)));
        // the top right corner in and down, then the bottom side down
        let Some((x, y)) = at(2) else { return };
        drag(&[(x, y), (x - 20.0 * scale, y + 15.0 * scale), (x - 40.0 * scale, y + 30.0 * scale)]);
        let Some((x, y)) = at(5) else { return };
        drag(&[(x, y), (x, y + 10.0 * scale), (x, y + 20.0 * scale)]);
        return;
    }
    if scene.starts_with("warp") {
        session.add_effect(false, 124);
        let Some(id) = session.effects(false).first().map(|e| e.id) else { return };
        if scene == "warp-bones" {
            rig(session);
            session.select_effect(Some(id));
            return;
        }
        let at =
            |k: usize| session.transform_gizmo().and_then(|g| g.warp_points.get(k).map(|p| (p.x * scale, p.y * scale)));
        let Some((x, y)) = at(5) else { return };
        drag(&[(x, y), (x + 10.0 * scale, y + 30.0 * scale), (x + 20.0 * scale, y + 60.0 * scale)]);
        let (mx, my) = rel(0.5, 0.42);
        drag(&[(mx, my), (mx + 15.0 * scale, my), (mx + 30.0 * scale, my)]);
        // the bottom right corner pulled out and down
        let Some((x, y)) = at(15) else { return };
        drag(&[(x, y), (x + 20.0 * scale, y + 20.0 * scale), (x + 40.0 * scale, y + 50.0 * scale)]);
        if scene == "warp-menu" {
            let Some(corner) = at(0) else { return };
            tap(corner);
        }
        return;
    }
    session.add_effect(false, 123);
    let Some(id) = session.effects(false).first().map(|e| e.id) else { return };
    for (x, y) in [(0.28, 0.33), (0.5, 0.33), (0.72, 0.33), (0.28, 0.43), (0.5, 0.43), (0.72, 0.43), (0.28, 0.53)] {
        tap(rel(x, y));
    }
    for (x, y) in [(0.5, 0.53), (0.72, 0.53)] {
        tap(rel(x, y));
    }
    match scene {
        "mesh" => {
            session.pick_mesh_mode(tooncraft_core::MeshMode::Transform);
            drag(&[rel(0.5, 0.43), rel(0.53, 0.46), rel(0.56, 0.48)]);
        }
        "mesh-cut" => {
            session.pick_mesh_mode(tooncraft_core::MeshMode::Cut);
            drag(&[rel(0.3, 0.34), rel(0.31, 0.37), rel(0.33, 0.4)]);
            drag(&[rel(0.29, 0.39), rel(0.33, 0.36), rel(0.36, 0.35)]);
        }
        "mesh-bones" => {
            rig(session);
            session.select_effect(Some(id));
        }
        _ => {}
    }
}

/// Generate Mesh and the mesh's smudge over a head of hair drawn in thick strokes: `made-mesh-before`
/// (a Mesh effect added, its add button's popover open at 67 %), `made-mesh` (Generate Mesh
/// pressed), `made-mesh-coarse` (at 200 %), `made-mesh-ring` (over a ring and a thin line, at 50 %),
/// `smudge-mesh-before` (the smudge in hand over the mesh), `smudge-mesh` (the hair's tips blown to
/// the right, a stroke each, the last still down with its ring) and `smudge-mesh-plain` (the same with
/// the mesh put down).
fn made_mesh_scene(session: &Session, state: &mut UiState, scene: &str, (w, h): (f32, f32), scale: f32) {
    use tooncraft_core::MeshMode;
    use tooncraft_core::editor::EffectControl;
    if !(scene.starts_with("made-mesh") || scene.starts_with("smudge-mesh")) {
        return;
    }
    // the canvas's room as it is once the timeline holds the drawing (it isn't fitted anew while the
    // pen is down)
    let (side, top) = (tooncraft_core::chrome::SIDE_BAR * scale, tooncraft_core::chrome::TOP_BAR * scale);
    let bottom = tooncraft_core::chrome::timeline_height(2, true) * scale;
    session.set_viewport(w * scale, h * scale, scale, side, top, side, bottom);
    let size = session.canvas_size();
    let (cw, ch) = (size.width as f32, size.height as f32);
    let clock = std::cell::Cell::new(0.0f64);
    // a pen at a place of the page (shares of it), a frame of the display after the last
    let pen = |phase, (x, y): (f32, f32)| {
        let m = session.view_map();
        let [a, b, c, d, e, f] = m.as_slice() else { return };
        let (x, y) = (x * cw, y * ch);
        clock.set(clock.get() + 0.016);
        session.pointer(PointerEvent {
            id: 1,
            phase,
            kind: PointerKind::Pen,
            x: a * x + c * y + e,
            y: b * x + d * y + f,
            pressure: 1.0,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: clock.get(),
        });
    };
    // a bend from a by b to c, in 24 steps; `lift` false leaves the pen down
    let curve = |a: (f32, f32), b: (f32, f32), c: (f32, f32), lift: bool| {
        pen(Phase::Down, a);
        for k in 1..=24 {
            let t = k as f32 / 24.0;
            let mix = |a: f32, b: f32, c: f32| (1.0 - t) * (1.0 - t) * a + 2.0 * t * (1.0 - t) * b + t * t * c;
            pen(Phase::Move, (mix(a.0, b.0, c.0), mix(a.1, b.1, c.1)));
        }
        if lift {
            pen(Phase::Up, c);
        }
    };
    session.tap_tool(tooncraft_core::Tool::Brush);
    // the size slider where it gives `px` pixels
    let sized = |px: f32| {
        let at = |t: f32| {
            session.set_brush_size(t);
            session.tool_state().size_px
        };
        let (least, most) = (at(0.0), at(1.0));
        session.set_brush_size((px - least) / (most - least).max(1.0));
    };
    if scene == "made-mesh-ring" {
        session.set_colour(0x2B_6C_E5);
        sized(110.0);
        let round = |t: f32| {
            let a = t * std::f32::consts::TAU;
            (0.36 + 0.16 * a.cos(), 0.5 + 0.16 * cw / ch * a.sin())
        };
        pen(Phase::Down, round(0.0));
        for k in 1..=72 {
            pen(Phase::Move, round(k as f32 / 72.0));
        }
        pen(Phase::Up, round(1.0));
        sized(5.0);
        curve((0.62, 0.85), (0.7, 0.1), (0.92, 0.35), true);
    } else {
        // the locks of hair, behind, then the head
        sized(90.0);
        for (k, colour) in [0x7A_2E_B8, 0x8F_3F_D1, 0x6A_25_A3, 0x9B_4D_DD, 0x7A_2E_B8].into_iter().enumerate() {
            session.set_colour(colour);
            let x = 0.40 + 0.05 * k as f32;
            let out = (k as f32 - 2.0) * 0.055;
            curve((x, 0.22), (x + out * 1.6, 0.5), (x + out * 0.9, 0.86), true);
        }
        session.set_colour(0xF3_C9_A5);
        sized(220.0);
        curve((0.46, 0.3), (0.5, 0.26), (0.54, 0.3), true);
        curve((0.54, 0.36), (0.5, 0.42), (0.46, 0.36), true);
    }
    session.add_effect(false, 123);
    // the quick guide adding an effect brings, put away
    session.quick_guide_skip();
    let id = session.mesh_card().id;
    let share = match scene {
        "made-mesh-coarse" => 2.0,
        "made-mesh-ring" => 0.5,
        _ => 0.67,
    };
    session.set_effect_number(false, id, EffectControl::MeshSpacing, share);
    if scene.starts_with("made-mesh") {
        state.popover = Some(crate::ui::Popover::AddMesh);
        // the add button: the second of the mesh's bar
        state.popover_anchor = egui::pos2(25.0, tooncraft_core::chrome::TOP_BAR + 1.5 * 50.0);
        if scene != "made-mesh-before" {
            session.press_effect_button(false, id, EffectControl::MeshGenerate);
        }
        return;
    }
    session.press_effect_button(false, id, EffectControl::MeshGenerate);
    session.pick_mesh_mode(MeshMode::Smudge);
    sized(460.0);
    if scene == "smudge-mesh-before" {
        return;
    }
    for k in (0..5).rev() {
        // where the lock's tip is
        let x = 0.40 + 0.05 * k as f32 + (k as f32 - 2.0) * 0.055 * 0.9;
        let last = k == 0 && scene == "smudge-mesh";
        curve((x - 0.01, 0.84), (x + 0.035, 0.84), (x + 0.07, 0.76), !last);
    }
    if scene == "smudge-mesh-plain" {
        session.mesh_back();
        session.select_effect(None);
    }
}

/// The Export page's scenes over a drawn project: `export` (Video), `export-mov`, `export-gif`,
/// `export-image`, `export-sequence`, `export-psd`, `export-project`, `export-type` (the types'
/// list pushed), `export-progress` (the overlay at 40 %); 1000 wide or more, the wide layout.
fn export_scene(session: &Session, state: &mut UiState, scene: &str) {
    use tooncraft_core::{ExportControl, ExportTab};
    let Some(rest) = scene.strip_prefix("export") else { return };
    state.export.open(session);
    let tab = match rest {
        "-gif" => ExportTab::Gif,
        "-image" => ExportTab::Image,
        "-sequence" => ExportTab::ImageSequence,
        "-psd" => ExportTab::Psd,
        "-project" => ExportTab::Project,
        _ => ExportTab::Video,
    };
    session.set_export_tab(tab);
    match rest {
        "-mov" => session.export_choose(ExportControl::FileType, 1),
        "-type" => state.export.show_choices(ExportControl::ExportType),
        "-progress" => state.export.shown_progress = Some(0.4),
        _ => {}
    }
}

/// The fill tool's scenes: `fill` (its options with their labels, as in the capture),
/// `fill-bar` (without the labels) and `fill-settings` (the sheet its More opens).
fn fill_scene(session: &Session, state: &mut UiState, scene: &str) {
    if !scene.starts_with("fill") {
        return;
    }
    session.tap_tool(tooncraft_core::Tool::Fill);
    state.labels = scene == "fill";
    if scene == "fill-settings" {
        state.popover = Some(crate::ui::Popover::Settings);
        state.settings.open(tooncraft_core::SettingsTab::Tools, true);
    }
}

/// The Plugins page's scenes, with the plugins the app comes with and a store of made-up ones:
/// `plugins` (the page itself), `plugins-browse` (the store's list) and `plugins-page` (one plugin's
/// page, not installed). The store's threads are waited for.
fn plugins_scene(session: &Session, state: &mut UiState, scene: &str) {
    let Some(shown) = scene.strip_prefix("plugins") else { return };
    let folder = std::env::temp_dir().join(format!("tooncraft-snapshot-plugins-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let kept = folder.join("plugins").to_string_lossy().into_owned();
    let plugins = tooncraft_core::plugins::Plugins::new(kept);
    session.use_plugins(std::sync::Arc::clone(&plugins));
    session.set_settings_tab(tooncraft_core::SettingsTab::Plugins);
    state.popover = Some(crate::ui::Popover::Settings);
    state.settings.open(tooncraft_core::SettingsTab::Plugins, false);
    let store = &mut state.settings.plugins.store;
    store.folder = Some(folder.join("plugin-store"));
    store.network = Some(std::sync::Arc::new(crate::plugin_store::sample::network()));
    if shown.is_empty() {
        return;
    }
    store.open(&plugins);
    store.settle();
    if shown == "-page" {
        store.open_page(&plugins, crate::plugin_store::sample::GRID.to_owned());
        store.settle();
    }
}

/// Settings' scenes: `settings-<tab>` (general, tools, import, appearance, gestures, keyboard,
/// backup, info), `settings-<tab>-end` scrolled to the end, `settings-recording` (Keyboard with
/// a shortcut waiting for keys), `pressure-curve` (with a point added) and `settings-choice` (the
/// effect quality's list).
fn settings_scene(session: &Session, state: &mut UiState, scene: &str) {
    use tooncraft_core::{Pref, SettingsControl, SettingsTab};
    let Some(rest) = scene.strip_prefix("settings-").or(if scene == "pressure-curve" { Some("curve") } else { None })
    else {
        return;
    };
    let (name, end) = match rest.strip_suffix("-end") {
        Some(n) => (n, true),
        None => (rest, false),
    };
    let tab = match name {
        "tools" | "curve" => SettingsTab::Tools,
        "import" => SettingsTab::Import,
        "appearance" => SettingsTab::Appearance,
        "gestures" => SettingsTab::Gestures,
        "keyboard" | "recording" => SettingsTab::Keyboard,
        "backup" => SettingsTab::Backup,
        "info" => SettingsTab::Info,
        _ => SettingsTab::General,
    };
    session.set_settings_tab(tab);
    state.popover = Some(crate::ui::Popover::Settings);
    state.settings.open(tab, false);
    if end {
        state.settings.scroll_to_end();
    }
    match name {
        "recording" => session.settings_record_keys(tooncraft_core::Shortcut::AddAnimationLayer),
        "curve" => {
            session.pressure_curve_press(0.5, 0.3, 0.02);
            state.settings.show_curve();
        }
        "choice" => state.settings.show_choices(SettingsControl::Pref { pref: Pref::EffectQuality }),
        _ => {}
    }
}

/// The colour picker's scenes, black as in a new project: `colour` (Classic), `colour-wheel`,
/// `colour-values`, `colour-palettes`, `colour-menu` (the first palette's menu), `colour-hex` (the
/// hexadecimal field typed in), `colour-filled` (Classic with recent colours and a hue).
fn colour_scene(session: &Session, state: &mut UiState, scene: &str, w: f32) {
    use tooncraft_core::ColourTab;
    let Some(rest) = scene.strip_prefix("colour") else { return };
    session.set_colour_hsv(0.0, 0.0, 0.0);
    let tab = match rest {
        "-wheel" => ColourTab::Wheel,
        "-values" | "-hex" => ColourTab::Values,
        "-palettes" | "-menu" => ColourTab::Palettes,
        _ => ColourTab::Classic,
    };
    session.select_colour_tab(tab);
    if rest == "-filled" {
        for c in [0x2E86C1, 0xE74C3C, 0xF1C40F, 0x27AE60, 0xFFFFFF] {
            session.set_colour(c);
            session.colour_picker_closed();
        }
        session.set_colour_hsv(50.0, 0.6, 0.97);
    }
    state.popover = Some(crate::ui::Popover::Colour);
    state.popover_anchor = egui::pos2(w - 25.0, 75.0);
    let card_left = state.popover_anchor.x - 25.0 - 24.0 - crate::colour::SIZE.x;
    let card_top = state.popover_anchor.y - 15.5;
    if rest == "-menu" {
        let more = egui::pos2(card_left + 400.0 - 10.0 - 30.0, card_top + 64.5 + 11.0);
        state.colour.menu = Some((0, more));
    }
    if rest == "-hex" {
        state.colour.hex_edit = Some("#FFFFFF".to_owned());
    }
}

/// The brush scenes: `brushes` (the library popover; `brushes-<n>` on collection n), `brush-editor` and `brush-editor-<tab>`
/// (stroke, shape, grain, scatter, size, opacity, rotation, dual, wetmix, colour, general),
/// `brush-mode` and `blend-mode` (the pickers), `textures-shape`, `textures-grain`,
/// `dual-enabled`.
fn brush_scene(session: &Session, state: &mut UiState, scene: &str) {
    use tooncraft_core::{Control, EditorTab, TextureKind};
    if let Some(n) = scene.strip_prefix("brushes") {
        session.open_brush_library();
        // `brushes-<n>`: the library showing collection n; `brushes-add`, `brushes-menu` and
        // `brushes-colmenu`: its "+" menu, a brush's and the collection's long-press menus
        if let Some(n) = n.strip_prefix('-').and_then(|n| n.parse::<u32>().ok()) {
            session.show_brush_collection(n);
        }
        let menu = match n {
            "-add" => "add",
            "-menu" => "brush",
            "-colmenu" => "collection",
            _ => "",
        };
        crate::brushes::open_menu(session, &mut state.brushes, menu, egui::Pos2::ZERO);
        state.popover = Some(crate::ui::Popover::Brushes);
        // the brush tool's button: the third in the tool bar
        state.popover_anchor = egui::pos2(25.0, tooncraft_core::chrome::TOP_BAR + 2.5 * 50.0);
        return;
    }
    let editor_scene = scene.starts_with("brush-editor")
        || scene.starts_with("textures")
        || ["brush-mode", "blend-mode", "dual-enabled"].contains(&scene);
    if !editor_scene {
        return;
    }
    session.open_brush_editor();
    let tab = match scene.strip_prefix("brush-editor-").unwrap_or("") {
        "shape" => EditorTab::Shape,
        "grain" => EditorTab::Grain,
        "scatter" => EditorTab::Scatter,
        "size" => EditorTab::Size,
        "opacity" => EditorTab::Opacity,
        "rotation" => EditorTab::Rotation,
        "dual" => EditorTab::DualBrush,
        "wetmix" => EditorTab::WetMix,
        "colour" => EditorTab::ColourDynamics,
        "general" => EditorTab::General,
        _ => EditorTab::Stroke,
    };
    session.select_editor_tab(tab);
    match scene {
        "brush-mode" => session.open_editor_picker(Some(Control::BrushMode)),
        "blend-mode" => session.open_editor_picker(Some(Control::BlendMode)),
        "textures-shape" => session.open_textures(Some(TextureKind::Shape)),
        "textures-grain" => session.open_textures(Some(TextureKind::Grain)),
        "dual-enabled" => {
            session.select_editor_tab(EditorTab::DualBrush);
            session.set_editor_toggle(Control::DualEnabled, true);
        }
        _ => {}
    }
}

/// The canvas's gestures over a new project (as the reference's landscape captures, 1133x744):
/// `flip` (three fingers moved 30.5 points down from frame 1, the timeline folded: the wheel on
/// frame 4), `flip-open` (the same with the timeline open), `tool-banner` (the eraser and then the
/// brush picked from the bar: "Brush Tool" over the canvas, the timeline folded).
fn gesture_scene(session: &Session, scene: &str, scale: f32) {
    if !matches!(scene, "flip" | "flip-open" | "tool-banner") {
        return;
    }
    open_new_project(session);
    session.set_timeline_expanded(scene == "flip-open");
    if scene == "tool-banner" {
        session.tap_tool(tooncraft_core::Tool::Eraser);
        session.tap_tool(tooncraft_core::Tool::Brush);
        return;
    }
    let finger = |id: u64, phase: Phase, x: f32, y: f32| {
        session.pointer(PointerEvent {
            id,
            phase,
            kind: PointerKind::Touch,
            x: x * scale,
            y: y * scale,
            pressure: 1.0,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time: 0.0,
        });
    };
    for (id, x) in [(1, 400.0), (2, 450.0), (3, 500.0)] {
        finger(id, Phase::Down, x, 300.0);
    }
    for (id, x) in [(1, 400.0), (2, 450.0), (3, 500.0)] {
        finger(id, Phase::Move, x, 330.5);
    }
}

/// Draws `output` (over the canvas of `session`, if any) and writes it as a PNG to `path`.
fn write(
    gpu: &Gpu,
    ctx: &egui::Context,
    output: egui::FullOutput,
    textures: egui::TexturesDelta,
    session: Option<&Session>,
    (pw, ph): (u32, u32),
    path: &str,
) -> Result<(), String> {
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("snapshot"),
        size: wgpu::Extent3d { width: pw, height: ph, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let mut canvas = Renderer::new(&gpu.device, format);
    let canvas_cmds = session.map(|s| s.render(&mut canvas, &gpu.device, &gpu.queue, &view, (pw, ph)));
    let mut interface = crate::interface::Interface::new(gpu, format);
    interface.take(gpu, textures);
    let jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
    let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: [pw, ph], pixels_per_point: output.pixels_per_point };
    let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("snapshot") });
    let load = if canvas_cmds.is_some() { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::BLACK) };
    let uploads = interface.draw(gpu, &mut encoder, (&view, load), &jobs, &screen);
    gpu.queue.submit(canvas_cmds.into_iter().chain(uploads).chain([encoder.finish()]));
    let pixels = read_texture(gpu, &target, pw, ph)?;
    let file = std::fs::File::create(path).map_err(|e| format!("{path}: {e}"))?;
    let mut png = png::Encoder::new(std::io::BufWriter::new(file), pw, ph);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    let mut writer = png.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&pixels).map_err(|e| e.to_string())?;
    log::info!("snapshot {pw}×{ph} written to {path}");
    Ok(())
}

/// The projects screen over a library of sample projects (made afresh in a folder of its own):
/// `projects` (the grid; landscape by its size), `projects-list`, `projects-select` (a project
/// checked), `projects-selectmode`, `projects-view` (the view popover), `projects-help`,
/// `projects-folder` (a folder among them), `projects-infolder` (inside it), `new-project`.
fn projects_scene(
    gpu: &Gpu,
    ctx: &egui::Context,
    path: &str,
    (w, h): (f32, f32),
    scale: f32,
    scene: &str,
) -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("tooncraft-snapshot-library-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // `projects-demo`: a first launch, the library holding only the demo project
    let made = if scene == "projects-demo" {
        Ok(ProjectLibrary::new(dir.to_string_lossy().into_owned()))
    } else {
        sample_library(&dir, scene)
    };
    let result = made.and_then(|library| {
        let mut st = crate::projects::ProjectsUi::default();
        // the reference's portrait screen has the status bar's 30 at the top; both have the home
        // indicator's 25 at the bottom
        st.insets = (if h > w { 30.0 } else { 0.0 }, 25.0);
        match scene {
            "projects-list" => library.set_view_mode(tooncraft_core::ViewMode::List),
            "projects-select" => library.long_press("Demo.tsproj".into()),
            "projects-delete" => {
                library.long_press("Demo.tsproj".into());
                st.confirm_delete = library.delete_prompt();
            }
            "projects-selectmode" => library.set_selecting(true),
            "projects-view" => st.popover = Some(crate::projects::Pop::View),
            "projects-help" => st.popover = Some(crate::projects::Pop::Help),
            "projects-infolder" => {
                library.tap("TC Test Folder".into());
            }
            "new-project" => st.sheet = Some(crate::projects::Sheet::new(library.recent_configs())),
            _ => {}
        }
        let (pw, ph) = ((w * scale).round() as u32, (h * scale).round() as u32);
        let clock = std::cell::Cell::new(0.0f64);
        let input = || {
            clock.set(clock.get() + 1.0);
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))),
                time: Some(clock.get()),
                ..Default::default()
            };
            if let Some(v) = raw.viewports.get_mut(&egui::ViewportId::ROOT) {
                v.native_pixels_per_point = Some(scale);
            }
            raw
        };
        let mut textures = egui::TexturesDelta::default();
        for _ in 0..2 {
            textures.append(
                ctx.run_ui(input(), |ui| {
                    crate::projects::show(ui, &library, &mut st);
                })
                .textures_delta,
            );
        }
        let mut output = ctx.run_ui(input(), |ui| {
            crate::projects::show(ui, &library, &mut st);
        });
        textures.append(std::mem::take(&mut output.textures_delta));
        write(gpu, ctx, output, textures, None, (pw, ph), path)
    });
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// A library in `dir` like the one the reference screens were taken of: "Unnamed" (a stroke
/// across it) made last, "Demo" before it, and for the folder scenes "TC Test Folder" too.
fn sample_library(dir: &std::path::Path, scene: &str) -> Result<std::sync::Arc<ProjectLibrary>, String> {
    let make = |name: &str, points: &[(f32, f32)], age: u64| -> Result<(), String> {
        let s = Session::with_canvas(1920, 1080, 24);
        s.set_viewport(1920.0, 1080.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        s.set_brush_size(0.12);
        let map = s.view_map();
        let at = |(x, y): (f32, f32)| {
            let m = |i: usize| map.get(i).copied().unwrap_or(0.0);
            let (a, b, c, d, e, f) = (m(0), m(1), m(2), m(3), m(4), m(5));
            (a * x + c * y + e, b * x + d * y + f)
        };
        for (i, pt) in points.iter().enumerate() {
            let phase = if i == 0 {
                Phase::Down
            } else if i + 1 == points.len() {
                Phase::Up
            } else {
                Phase::Move
            };
            let (x, y) = at(*pt);
            s.pointer(PointerEvent {
                id: 1,
                phase,
                kind: PointerKind::Pen,
                x,
                y,
                pressure: 1.0,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time: 0.0,
            });
        }
        let file = dir.join(format!("{name}.tsproj"));
        let bytes = s.project_file().map_err(|e| e.to_string())?;
        std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
        // named through the library, as a user would
        ProjectLibrary::new(dir.to_string_lossy().into_owned())
            .rename(format!("{name}.tsproj"), name.to_owned())
            .map_err(|e| e.to_string())?;
        let when = std::time::SystemTime::now() - std::time::Duration::from_secs(age);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .and_then(|f| f.set_modified(when))
            .map_err(|e| e.to_string())?;
        Ok(())
    };
    // a "W", and a wave
    let w: Vec<(f32, f32)> = (0..=40)
        .map(|i| {
            let t = i as f32 / 40.0;
            (400.0 + t * 1000.0, 300.0 + 400.0 * (t * std::f32::consts::PI * 3.0).sin().abs())
        })
        .collect();
    let wave: Vec<(f32, f32)> = (0..=40)
        .map(|i| {
            let t = i as f32 / 40.0;
            (400.0 + t * 1100.0, 540.0 + 250.0 * (t * std::f32::consts::PI * 2.0).cos())
        })
        .collect();
    make("Demo", &wave, 7200)?;
    make("Unnamed", &w, 3600)?;
    let library = ProjectLibrary::new(dir.to_string_lossy().into_owned());
    // as if a project of the default size had been made
    std::fs::write(dir.join(".library"), br#"{"v":1,"recent":[{"w":1920,"h":1080,"fps":24,"workflow":0}]}"#)
        .map_err(|e| e.to_string())?;
    let library = if scene.contains("folder") {
        std::fs::create_dir(dir.join("TC Test Folder")).map_err(|e| e.to_string())?;
        ProjectLibrary::new(dir.to_string_lossy().into_owned())
    } else {
        drop(library);
        ProjectLibrary::new(dir.to_string_lossy().into_owned())
    };
    Ok(library)
}

/// Opens a new project as the New Project sheet's Create makes it (1920 × 1080 at 24 fps, frame 1
/// holding no drawing yet), from its file in a library of its own.
fn open_new_project(session: &Session) {
    let dir = std::env::temp_dir().join(format!("tooncraft-snapshot-new-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    if std::fs::create_dir_all(&dir).is_ok() {
        let library = ProjectLibrary::new(dir.to_string_lossy().into_owned());
        let config = tooncraft_core::ProjectConfig {
            name: "Unnamed".into(),
            width: 1920,
            height: 1080,
            fps: 24,
            keyframing: false,
        };
        match library.create(config).map(|path| session.open_project(path)) {
            Ok(Ok(_)) => {}
            Ok(Err(e)) | Err(e) => log::error!("snapshot: a new project: {e}"),
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Sets the project up for a scene: `fresh`, `menu`, `help` and `new-expanded` are a new project as
/// the app makes it, the last with the timeline open; `expanded` opens the timeline on an empty drawing;
/// `drawn` draws a few frames and turns the onion skin on.
fn stage(session: &Session, scene: &str, screen: (f32, f32)) {
    if scene == "fresh" || scene == "new-expanded" || scene == "menu" || scene == "help" {
        open_new_project(session);
    }
    if scene == "fresh" || scene == "menu" || scene == "help" {
        return;
    }
    session.set_timeline_expanded(true);
    if ![
        "drawn",
        "onion",
        "loop",
        "rowmenu",
        "rowmenu-alpha",
        "rowmenu-paste",
        "timeline-paste-rows",
        "timeline-rasterize",
        "drawingmenu",
        "scenes",
        "timeline-drag",
        "timeline-group",
        "timeline-several",
        "timeline-select",
        "timeline-drawings",
        "timeline-move",
        "timeline-move-refused",
        "timeline-cells",
        "timeline-group-fx",
    ]
    .contains(&scene)
        && !scene.starts_with("layers")
        && !scene.starts_with("colour")
        && !scene.starts_with("export")
        && !scene.starts_with("library")
    {
        return;
    }
    let (w, h) = screen;
    let stroke = |x0: f32, y0: f32, x1: f32, y1: f32| {
        for (i, phase) in [Phase::Down, Phase::Move, Phase::Move, Phase::Up].into_iter().enumerate() {
            let t = i as f32 / 3.0;
            let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
            session.pointer(PointerEvent {
                id: 1,
                phase,
                kind: PointerKind::Pen,
                x,
                y,
                pressure: 0.8,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time: 0.0,
            });
        }
    };
    for i in 0..3 {
        let dx = i as f32 * w * 0.06;
        stroke(w * 0.35 + dx, h * 0.38, w * 0.55 + dx, h * 0.44);
        session.add_drawing();
    }
    stroke(w * 0.5, h * 0.36, w * 0.7, h * 0.45);
    if scene.starts_with("layers") || scene == "properties" {
        session.add_drawing_layer();
        stroke(w * 0.4, h * 0.42, w * 0.6, h * 0.4);
    } else if !scene.starts_with("library") {
        session.set_onion_skin(true);
    }
}

/// A movie painted here (no file read): a sky over a ground, a disc crossing it over the seconds,
/// a bar along the bottom growing with them.
struct PaintedMovie;

impl tooncraft_core::VideoDecoder for PaintedMovie {
    fn probe(&self, _path: String) -> Option<tooncraft_core::VideoFacts> {
        Some(tooncraft_core::VideoFacts { width: 320, height: 180, fps: 30.0, duration: 4.0, has_sound: true })
    }

    fn picture(&self, _path: String, seconds: f64) -> Option<tooncraft_core::VideoPicture> {
        let (w, h) = (320u32, 180u32);
        let t = (seconds / 4.0).clamp(0.0, 1.0) as f32;
        let (cx, cy, r) = (40.0 + 240.0 * t, 80.0, 26.0);
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f32, y as f32);
                let px = if (fx - cx).hypot(fy - cy) < r {
                    [0xF2, 0xB1, 0x34]
                } else if y >= 168 && fx < 320.0 * t {
                    [0xE5, 0x43, 0x2B]
                } else if y > 120 {
                    [0x4E, 0x8B, 0x3A]
                } else {
                    let k = fy / 120.0;
                    [(0x5A as f32 + 60.0 * k) as u8, (0x9B as f32 + 40.0 * k) as u8, 0xE0]
                };
                pixels.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        Some(tooncraft_core::VideoPicture { width: w, height: h, pixels, layout: Default::default() })
    }

    fn sound(&self, _path: String) -> Option<tooncraft_core::SoundSamples> {
        None
    }

    fn close(&self, _path: String) {}
}

/// `video`: a painted 4 s movie at 30 fps taken in by Add Layer › Video on frame 1, shown at frame
/// 49 (two seconds in: the disc half way); `video-clip`: its own clip opened from the Library (the
/// video row's one cell over its 120 frames, the movie's sound row under it); `library-videos`: the
/// Library on its Videos tab; `library-audio`: on Audio Clips with a sound taken in;
/// `import-progress`: the progress sheet over the Library, a movie two fifths read.
fn video_scene(session: &Session, state: &mut UiState, scene: &str) {
    if !matches!(scene, "video" | "video-clip" | "library-videos" | "library-audio" | "import-progress") {
        return;
    }
    let folder = std::env::temp_dir().join("tooncraft-snapshot-videos");
    let movie = folder.join("beach.mov");
    if std::fs::create_dir_all(&folder).is_err() || std::fs::write(&movie, b"painted").is_err() {
        return;
    }
    session.set_video_decoder(std::sync::Arc::new(PaintedMovie), folder.to_string_lossy().into_owned());
    session.import_video("beach.mov".to_owned(), movie.to_string_lossy().into_owned());
    session.go_to_frame(49);
    session.set_timeline_expanded(true);
    match scene {
        "video-clip" => {
            session.open_clip_library();
            session.set_library_tab(tooncraft_core::LibraryTab::AnimationClips);
            if let Some(id) = session.clip_library().items.first().map(|i| i.id) {
                session.library_long_press(id);
                session.library_action(tooncraft_core::ClipAction::Edit);
            }
            session.go_to_frame(61);
            session.select_layer(0);
        }
        "library-videos" | "library-audio" | "import-progress" => {
            if scene == "import-progress" {
                state.media.show_sheet(tooncraft_core::ProgressSheet {
                    title: "Importing Video Clip".to_owned(),
                    fraction: 0.4,
                    cancellable: true,
                });
            }
            if scene == "library-audio" {
                session.import_sound("Wind.wav".to_owned(), tone_wav(2.0, 330.0, false), None);
            }
            state.clip_library.open(session);
            state.popover = Some(crate::ui::Popover::Library);
            let tab = if scene == "library-videos" {
                tooncraft_core::LibraryTab::Videos
            } else {
                tooncraft_core::LibraryTab::AudioClips
            };
            session.set_library_tab(tab);
        }
        _ => {}
    }
    session.settle_videos(5000);
}
