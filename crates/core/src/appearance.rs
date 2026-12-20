//! Settings' looks the canvas and the editor's layout take: the background grid round the canvas
//! (Appearance › Show a Background Grid), the left-handed layout (Appearance › Left Handed: the side
//! bars and the Layers panel change sides), and the brush's outline (Tools › Brush › Cursor Enabled
//! while a stroke is drawn, Cursor Hover Preview while a pen hovers).

use crate::gpu::BackgroundGrid;
use tooncraft_engine::brush::stroke::Colours;
use tooncraft_engine::brush::{BrushMode, Sample, StrokeBuilder};
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::geom::Vec2;

use crate::chrome;
use crate::settings::Pref;
use crate::{PointerEvent, PointerKind, Session, State, Tool};

/// The grid: its squares and lines (interface units, fixed on the screen) and how far its lines
/// are the surround mixed toward the middle grey.
pub const GRID_PERIOD: f32 = 15.0;
pub const GRID_LINE: f32 = 1.5;
pub const GRID_MIX: f32 = 0.1;
/// The brush outline: its line (interface units); hovering, its opacity falls as 9 × (1 − the
/// pen's height in its hover range), and its stamp is never smaller than this (canvas pixels).
pub const CURSOR_LINE: f32 = 1.0;
pub const HOVER_FADE: f32 = 9.0;
pub const MIN_HOVER_STAMP: f32 = 6.0;

/// The grid's line colour over the surround `surround` (`0xRRGGBB`).
#[uniffi::export]
pub fn grid_line_colour(surround: u32) -> u32 {
    chrome::over(0x80_8080, GRID_MIX, surround)
}

/// The grid the renderer draws round the canvas, while Settings shows it.
pub(crate) fn background_grid(st: &State) -> Option<BackgroundGrid> {
    if !st.prefs.on(Pref::BackgroundGrid) {
        return None;
    }
    let d = st.editor.viewport().density.max(0.1);
    let c = Rgba::from_rgb_hex(grid_line_colour(st.editor.surround()));
    Some(BackgroundGrid { period: GRID_PERIOD * d, width: GRID_LINE * d, colour: [c.r, c.g, c.b, 1.0] })
}

/// The editor's sides: where its two side bars and the Layers / Properties panel go on a screen
/// `width` wide. Left-handed, the tool bar goes to the right and the other bar (colour, layers,
/// properties, undo) to the left, the panel beside it on the left.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct EditorSides {
    pub left_handed: bool,
    /// The tool bar's and the other bar's left edges.
    pub tools_x: f32,
    pub other_x: f32,
    /// The panel's left edge, and whether it slides out to the left.
    pub panel_x: f32,
    pub panel_from_left: bool,
}

/// The sides on a screen `width` wide.
#[uniffi::export]
pub fn editor_sides(width: f32, left_handed: bool) -> EditorSides {
    let right = width - chrome::SIDE_BAR;
    if left_handed {
        EditorSides { left_handed, tools_x: right, other_x: 0.0, panel_x: chrome::SIDE_BAR, panel_from_left: true }
    } else {
        EditorSides {
            left_handed,
            tools_x: 0.0,
            other_x: right,
            panel_x: right - chrome::PANEL_WIDTH,
            panel_from_left: false,
        }
    }
}

/// The brush's outline on the screen: an outline of its stamp (interface units), its middle, its
/// width and height, its turn (radians, clockwise on the screen), its opacity and line, drawn in
/// black over the canvas. A round tip's is the ellipse they make; any other tip's, the closed
/// loops of `outline` round what it covers at all (its picture turned, flipped and stretched as
/// its stamp is).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BrushCursor {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub angle: f32,
    pub opacity: f32,
    pub line: f32,
    pub outline: Vec<Vec<crate::GizmoPoint>>,
}

/// Where the pen is for the outline: drawing (the latest event while a stroke is laid) or
/// hovering (screen pixels, its height in the hover range 0..1, tilt and lean).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct CursorState {
    pub drawing: Option<(Vec2, f32, f32, f32)>,
    pub hover: Option<(Vec2, f32, f32, f32)>,
}

impl CursorState {
    /// A pointer event came, the editor stroking (or not) after it.
    pub fn follow(&mut self, ev: &PointerEvent, stroking: bool) {
        let ends = matches!(ev.phase, crate::Phase::Up | crate::Phase::Cancel);
        self.drawing = (stroking && !ends).then(|| {
            let p = if ev.pressure.is_finite() && ev.pressure > 0.0 { ev.pressure.min(1.0) } else { 1.0 };
            (Vec2::new(ev.x, ev.y), p, ev.tilt, ev.orientation)
        });
        if ev.kind == PointerKind::Pen || ev.kind == PointerKind::Touch {
            // a pen touching (or a finger) ends the hover
            self.hover = None;
        }
    }
}

/// The tool's Cursor Enabled switch, for the brush, eraser and smudge.
fn cursor_switch(tool: Tool) -> Option<Pref> {
    match tool {
        Tool::Brush => Some(Pref::CursorBrush),
        Tool::Eraser => Some(Pref::CursorEraser),
        Tool::Smudge => Some(Pref::CursorSmudge),
        _ => None,
    }
}

/// The stamp the held brush lays at screen pixel `at` with `pressure`, `tilt` and `lean`: its
/// middle on the screen (pixels) and its width, height (pixels) and turn on the screen.
fn stamp(st: &State, at: Vec2, pressure: f32, tilt: f32, lean: f32, least: f32) -> Option<(Vec2, f32, f32, f32)> {
    let e = &st.editor;
    let view = e.shown_view();
    let canvas = view.inverse()?.apply(at);
    let colours = Colours { primary: Rgba::BLACK, secondary: Rgba::BLACK };
    let mut b = StrokeBuilder::new(e.brush(), e.brush_size_px(), colours, 0);
    let sample = Sample { tilt, orientation: lean, ..Sample::new(canvas.x, canvas.y, pressure) };
    let mut dabs = b.add(sample);
    if dabs.is_empty() {
        dabs = b.finish();
    }
    let d = dabs.first()?;
    let scale = (view.a * view.d - view.b * view.c).abs().sqrt();
    let turn = view.b.atan2(view.a);
    let w = (2.0 * d.radius).max(least) * scale;
    Some((at, w, w * d.aspect.clamp(0.01, 1.0), d.angle + turn))
}

impl State {
    /// The brush outline to draw now, if any.
    pub(crate) fn brush_cursor(&self) -> Option<BrushCursor> {
        let tool = self.editor.tool();
        if self.editor.mesh_smudge_active() {
            return self.mesh_smudge_cursor();
        }
        let switch = cursor_switch(tool)?;
        let density = self.editor.viewport().density.max(1e-3);
        let out = |(at, w, h, angle): (Vec2, f32, f32, f32), opacity: f32| {
            let (sin, cos) = angle.sin_cos();
            // the tip's loops (in its square, −1..1 each way) laid on the stamp
            let tip = tooncraft_engine::brush::footprint::stamp_outline(self.editor.brush());
            let place = |p: &Vec2| {
                let (x, y) = (p.x * w / 2.0, p.y * h / 2.0);
                crate::GizmoPoint { x: (at.x + x * cos - y * sin) / density, y: (at.y + x * sin + y * cos) / density }
            };
            let outline = tip
                .as_ref()
                .map_or_else(Vec::new, |loops| loops.iter().map(|lp| lp.iter().map(place).collect()).collect());
            BrushCursor {
                x: at.x / density,
                y: at.y / density,
                width: w / density,
                height: h / density,
                angle,
                opacity,
                line: CURSOR_LINE,
                outline,
            }
        };
        if self.editor.stroking() {
            let (at, p, tilt, lean) = self.cursor.drawing?;
            let vector =
                (self.editor.brush().mode == BrushMode::VectorStroke && tool == Tool::Brush) || self.editor.trimming();
            if !self.prefs.on(switch) || vector {
                return None;
            }
            return Some(out(stamp(self, at, p, tilt, lean, 0.0)?, 1.0));
        }
        let (at, height, tilt, lean) = self.cursor.hover?;
        if !self.prefs.on(Pref::HoverPreview) {
            return None;
        }
        // the pressure a touch would start with
        let p = self.touches.curve.as_ref().map_or(0.0, |c| c.apply(0.0));
        let opacity = (HOVER_FADE * (1.0 - height)).clamp(0.0, 1.0);
        (opacity > 0.0).then_some(())?;
        Some(out(stamp(self, at, p, tilt, lean, MIN_HOVER_STAMP)?, opacity))
    }
}

impl State {
    /// The ring round what the mesh tool's smudge pushes: always while it pushes (there is no paint
    /// to show where the brush is), and as a brush's while a pen hovers.
    fn mesh_smudge_cursor(&self) -> Option<BrushCursor> {
        let density = self.editor.viewport().density.max(1e-3);
        let view = self.editor.shown_view();
        let scale = (view.a * view.d - view.b * view.c).abs().sqrt();
        let across = self.editor.brush_size_px() * scale / density;
        let ring = |at: Vec2, opacity: f32| BrushCursor {
            x: at.x / density,
            y: at.y / density,
            width: across,
            height: across,
            angle: 0.0,
            opacity,
            line: CURSOR_LINE,
            outline: Vec::new(),
        };
        if self.editor.mesh_smudging() {
            let (at, ..) = self.cursor.drawing?;
            return Some(ring(at, 1.0));
        }
        let (at, height, ..) = self.cursor.hover.filter(|_| self.prefs.on(Pref::HoverPreview))?;
        let opacity = (HOVER_FADE * (1.0 - height)).clamp(0.0, 1.0);
        (opacity > 0.0).then(|| ring(at, opacity))
    }
}

/// What the editor's looks from Settings are.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct AppearanceState {
    pub left_handed: bool,
    pub background_grid: bool,
    /// Settings' Checker Pattern in Thumbnails: the checker behind the layers' and drawings'
    /// pictures (off: the plain paper, `Theme::thumbnail_paper`).
    pub checker_thumbnails: bool,
}

#[uniffi::export]
impl Session {
    /// The looks Settings gives the editor: left-handed, the background grid.
    pub fn appearance(&self) -> AppearanceState {
        self.with(|st| AppearanceState {
            left_handed: st.prefs.on(Pref::LeftHanded),
            background_grid: st.prefs.on(Pref::BackgroundGrid),
            checker_thumbnails: st.prefs.on(Pref::CheckerThumbnails),
        })
    }

    /// A pen hovers over the canvas at `x`, `y` (screen pixels, as pointer events), `height` up its
    /// hover range (0 touching … 1 its top), with `tilt` and `orientation` as pointer events have
    /// them. Only pens: a mouse moving over the canvas isn't a pen hovering.
    pub fn pen_hover(&self, x: f32, y: f32, height: f32, tilt: f32, orientation: f32) {
        if !(x.is_finite() && y.is_finite()) {
            return;
        }
        let h = if height.is_finite() { height.clamp(0.0, 1.0) } else { 0.0 };
        let t = if tilt.is_finite() { tilt } else { 0.0 };
        let o = if orientation.is_finite() { orientation } else { 0.0 };
        self.with(|st| st.cursor.hover = Some((Vec2::new(x, y), h, t, o)));
    }

    /// The pen left the hover range.
    pub fn pen_hover_end(&self) {
        self.with(|st| st.cursor.hover = None);
    }

    /// The brush outline to draw over the canvas now (interface units), if any.
    pub fn brush_cursor(&self) -> Option<BrushCursor> {
        self.with(|st| st.brush_cursor())
    }
}

#[cfg(test)]
mod tests;
