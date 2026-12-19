use super::*;
use crate::{Phase, SettingsControl};

#[test]
fn the_grid_is_the_surround_a_tenth_toward_grey_in_squares_of_fifteen() {
    // dark #141414 → #1F1F1F, light #B4B4B4 → #AFAFAF
    assert_eq!(grid_line_colour(0x141414), 0x1F1F1F);
    assert_eq!(grid_line_colour(0xB4B4B4), 0xAFAFAF);
    let s = Session::with_canvas(64, 64, 24);
    s.set_viewport(1488.0, 2266.0, 2.0, 0.0, 0.0, 0.0, 0.0);
    assert!(s.with(|st| background_grid(st)).is_none());
    assert!(!s.appearance().background_grid);
    s.settings_toggle(SettingsControl::Pref { pref: Pref::BackgroundGrid }, true);
    let g = s.with(|st| background_grid(st)).unwrap();
    // 30 pixels a square, 3 a line at twice the density
    assert_eq!((g.period, g.width), (30.0, 3.0));
    let want = Rgba::from_rgb_hex(0x1F1F1F);
    assert_eq!(g.colour, [want.r, want.g, want.b, 1.0]);
    assert!(s.appearance().background_grid);
}

#[test]
fn left_handed_swaps_the_bars_and_puts_the_panel_on_the_left() {
    let r = editor_sides(744.0, false);
    assert_eq!((r.tools_x, r.other_x, r.panel_x, r.panel_from_left), (0.0, 694.0, 394.0, false));
    let l = editor_sides(744.0, true);
    assert_eq!((l.tools_x, l.other_x, l.panel_x, l.panel_from_left), (694.0, 0.0, 50.0, true));
    let s = Session::new();
    assert!(!s.appearance().left_handed);
    s.settings_toggle(SettingsControl::Pref { pref: Pref::LeftHanded }, true);
    assert!(s.appearance().left_handed);
}

fn pen(s: &Session, phase: Phase, x: f32, y: f32, pressure: f32) {
    s.pointer(PointerEvent {
        id: 7,
        phase,
        kind: PointerKind::Pen,
        x,
        y,
        pressure,
        radius: 0.0,
        tilt: 0.0,
        orientation: 0.0,
        time: 0.0,
    });
}

#[test]
fn cursor_enabled_outlines_the_stamp_only_while_drawing() {
    let s = Session::with_canvas(400, 400, 24);
    s.set_viewport(400.0, 400.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    s.tap_tool(Tool::Brush);
    let size = s.edit(|e| e.brush_size_px());
    let scale = s.edit(|e| {
        let v = e.shown_view();
        (v.a * v.d - v.b * v.c).abs().sqrt()
    });
    // off by default: nothing while drawing
    pen(&s, Phase::Down, 200.0, 200.0, 1.0);
    assert!(s.brush_cursor().is_none());
    pen(&s, Phase::Up, 200.0, 200.0, 1.0);
    s.settings_toggle(SettingsControl::Pref { pref: Pref::CursorBrush }, true);
    assert!(s.brush_cursor().is_none(), "not before a stroke");
    pen(&s, Phase::Down, 200.0, 200.0, 1.0);
    pen(&s, Phase::Move, 220.0, 210.0, 1.0);
    let c = s.brush_cursor().expect("an outline while drawing");
    assert_eq!((c.x, c.y, c.opacity, c.line), (220.0, 210.0, 1.0, 1.0));
    assert!(c.width > 0.0 && c.width <= size * scale + 1e-3, "{} vs {}", c.width, size * scale);
    pen(&s, Phase::Up, 220.0, 210.0, 1.0);
    assert!(s.brush_cursor().is_none(), "gone when the stroke ends");
    // the eraser has its own switch
    s.tap_tool(Tool::Eraser);
    pen(&s, Phase::Down, 100.0, 100.0, 1.0);
    assert!(s.brush_cursor().is_none());
    pen(&s, Phase::Up, 100.0, 100.0, 1.0);
}

#[test]
fn a_trim_shows_its_way_over_the_canvas_and_no_outline() {
    let s = Session::with_canvas(400, 400, 24);
    s.set_viewport(800.0, 800.0, 2.0, 0.0, 0.0, 0.0, 0.0);
    s.settings_toggle(SettingsControl::Pref { pref: Pref::CursorEraser }, true);
    // the line brush, on the eraser too
    let pick = |tool: Tool| {
        s.tap_tool(tool);
        let sets = s.brush_library().collections.len() as u32;
        let at = (0..sets).find_map(|c| {
            s.show_brush_collection(c);
            s.brush_library().brushes.iter().position(|b| b.name == "Round Line" && b.vector_stroke)
        });
        s.pick_brush(at.expect("a stock line brush") as u32);
    };
    let drag = |from: (f32, f32), to: (f32, f32)| {
        pen(&s, Phase::Down, from.0, from.1, 1.0);
        for k in 1..=10 {
            let t = k as f32 / 10.0;
            pen(&s, Phase::Move, from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t, 1.0);
        }
    };
    pick(Tool::Brush);
    drag((200.0, 400.0), (600.0, 400.0));
    assert!(s.trim_line().is_none() && s.brush_cursor().is_none());
    pen(&s, Phase::Up, 600.0, 400.0, 1.0);
    pick(Tool::Eraser);
    assert!(s.trim_line().is_none());
    drag((400.0, 300.0), (400.0, 500.0));
    let line = s.trim_line().expect("the swipe's way");
    assert_eq!((line.colour, line.width), (0x00BAFF, 1.5));
    // in interface units: half the pixels
    assert!(line.points.len() >= 8 && line.points.len().is_multiple_of(2));
    assert!((line.points[0] - 200.0).abs() < 0.5 && (line.points[1] - 150.0).abs() < 0.5, "{:?}", line.points);
    assert!(s.brush_cursor().is_none());
    pen(&s, Phase::Up, 400.0, 500.0, 1.0);
    assert!(s.trim_line().is_none());
    // the line, meeting nothing, went whole
    let left = s.edit(|e| {
        e.current_drawing()
            .map(|d| d.layers.iter().filter_map(|l| l.vector.as_ref()).map(|a| a.shapes.len()).sum::<usize>())
    });
    assert_eq!(left, Some(0));
    // a brush that cuts by its width shows its outline as before
    s.tap_tool(Tool::Brush);
    drag((200.0, 400.0), (600.0, 400.0));
    pen(&s, Phase::Up, 600.0, 400.0, 1.0);
    s.tap_tool(Tool::Eraser);
    s.show_brush_collection(0);
    s.pick_brush(0);
    drag((400.0, 300.0), (400.0, 500.0));
    assert!(s.brush_cursor().is_some() && s.trim_line().is_none());
}

#[test]
fn hovering_shows_the_outline_fading_near_the_top_of_the_range() {
    let s = Session::with_canvas(400, 400, 24);
    s.set_viewport(800.0, 800.0, 2.0, 0.0, 0.0, 0.0, 0.0);
    s.tap_tool(Tool::Brush);
    s.pen_hover(400.0, 300.0, 0.5, 0.0, 0.0);
    assert!(s.brush_cursor().is_none(), "off by default");
    s.settings_toggle(SettingsControl::Pref { pref: Pref::HoverPreview }, true);
    let c = s.brush_cursor().unwrap();
    // interface units: half the pixels at density 2; full opacity low in the range
    assert_eq!((c.x, c.y, c.opacity), (200.0, 150.0, 1.0));
    assert!(c.width >= MIN_HOVER_STAMP / 2.0 - 1e-3);
    s.pen_hover(400.0, 300.0, 0.95, 0.0, 0.0);
    assert!((s.brush_cursor().unwrap().opacity - 0.45).abs() < 1e-4);
    s.pen_hover(400.0, 300.0, 1.0, 0.0, 0.0);
    assert!(s.brush_cursor().is_none(), "at the top of the range it has faded away");
    // the pen touches: the hover goes
    s.pen_hover(400.0, 300.0, 0.2, 0.0, 0.0);
    pen(&s, Phase::Down, 400.0, 300.0, 0.5);
    pen(&s, Phase::Up, 400.0, 300.0, 0.5);
    assert!(s.brush_cursor().is_none());
    // the pen leaves; another tool shows none
    s.pen_hover(400.0, 300.0, 0.2, 0.0, 0.0);
    assert!(s.brush_cursor().is_some());
    s.pen_hover_end();
    assert!(s.brush_cursor().is_none());
    s.pen_hover(400.0, 300.0, 0.2, 0.0, 0.0);
    s.tap_tool(Tool::Fill);
    assert!(s.brush_cursor().is_none());
    s.tap_tool(Tool::Smudge);
    assert!(s.brush_cursor().is_some(), "the smudge shares the hover preview");
}

#[test]
fn a_pictured_tips_outline_goes_round_its_picture_on_the_stamp() {
    let s = Session::with_canvas(400, 400, 24);
    s.set_viewport(800.0, 800.0, 2.0, 0.0, 0.0, 0.0, 0.0);
    s.tap_tool(Tool::Brush);
    s.settings_toggle(SettingsControl::Pref { pref: Pref::HoverPreview }, true);
    // the round tip: its ellipse, no loops
    s.pen_hover(400.0, 300.0, 0.0, 0.0, 0.0);
    let round = s.brush_cursor().unwrap();
    assert!(round.outline.is_empty());
    // a flat tip: one loop round it, across the stamp's width and a third of its height
    s.edit(|e| {
        assert!(e.open_brush_editor());
        e.edit_brush(|b| b.working.shape = "tooncraft.texture.shape.flat_tip".into());
        e.close_brush_editor(true);
    });
    let c = s.brush_cursor().unwrap();
    assert_eq!(c.outline.len(), 1);
    let xs: Vec<f32> = c.outline[0].iter().map(|p| p.x).collect();
    let ys: Vec<f32> = c.outline[0].iter().map(|p| p.y).collect();
    let span = |v: &[f32]| v.iter().cloned().fold(f32::MIN, f32::max) - v.iter().cloned().fold(f32::MAX, f32::min);
    assert!(span(&xs) > 0.8 * c.width && span(&xs) <= c.width + 1e-3, "{} of {}", span(&xs), c.width);
    assert!(span(&ys) < 0.4 * c.height, "{} of {}", span(&ys), c.height);
    // round its middle, in interface units
    let mid =
        |v: &[f32]| (v.iter().cloned().fold(f32::MIN, f32::max) + v.iter().cloned().fold(f32::MAX, f32::min)) / 2.0;
    assert!((mid(&xs) - 200.0).abs() < 0.05 * c.width && (mid(&ys) - 150.0).abs() < 0.05 * c.width);
    // the view turned a quarter: the loop stands up
    s.move_view(400.0, 300.0, 0.0, 0.0, 1.0, std::f32::consts::FRAC_PI_2);
    let c = s.brush_cursor().unwrap();
    let xs: Vec<f32> = c.outline[0].iter().map(|p| p.x).collect();
    let ys: Vec<f32> = c.outline[0].iter().map(|p| p.y).collect();
    assert!(span(&ys) > 0.8 * c.width && span(&xs) < 0.4 * c.width, "{} {}", span(&xs), span(&ys));
}
