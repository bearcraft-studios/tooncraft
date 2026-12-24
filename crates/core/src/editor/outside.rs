//! Brush engines outside the app's own (a plugin's, `docs/plugins.md`, Brush engines): asked as each
//! paint stroke starts whether they lay it. The editor knows nothing of who they are: it hands them
//! the brush and the stroke's start, and takes back the brush as they draw it (its tips, texture,
//! second stroke and blend) and the engine that makes its stamps. None: the brush draws as the app
//! read it.

use tooncraft_engine::brush::textures::BrushTexture;
use tooncraft_engine::brush::{BrushSettings, Outside};
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::paint::BuildUp;

/// A stroke starting, as an outside engine is told it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EngineStart {
    /// The colour and the secondary colour.
    pub colour: Rgba,
    pub secondary: Rgba,
    /// The size the slider asks for, and where the brush starts, in the layer's own pixels.
    pub size: f32,
    pub start_size: f32,
    /// The strength slider (0..1).
    pub strength: f32,
    /// 0 the brush, 1 the eraser, 2 the smudge.
    pub tool: u8,
    /// 0 a finger, 1 a pen.
    pub pointer: u8,
    pub seed: u32,
    /// How far the canvas is turned on the screen (radians).
    pub turn: f32,
    /// The layer's own size, pixels.
    pub canvas: [f32; 2],
    /// How many of the screen's points (Android's dp) a pixel of the layer spans; none for a stroke
    /// drawn on no view (a brush's preview).
    pub seen_at: Option<f32>,
}

/// How an outside engine lays a stroke.
pub(crate) struct EngineStroke {
    /// The brush as the engine draws it: its blend mode, its texture (as a grain), its second brush
    /// and the settings the app's painting reads.
    pub brush: BrushSettings,
    /// The pictures its stamps pick from (each names one), and its second stroke's.
    pub tips: &'static [&'static BrushTexture],
    pub second_tips: &'static [&'static BrushTexture],
    /// How its stamps build up where they cross, and its second stroke's.
    pub build: BuildUp,
    pub second_build: BuildUp,
    /// Its stamps move paint (laid as a smudge's, whatever the tool but the eraser).
    pub smudges: bool,
    /// It erases, whatever the tool.
    pub erases: bool,
    /// What makes its stamps.
    pub engine: Outside,
}

/// The brush engines outside the app the editor asks.
pub(crate) trait StrokeEngines: Send + Sync {
    /// How a stroke of `brush` starting as `start` says is laid by the engine that made the brush,
    /// if that is on and ready: none draws it as the app read it. Called on the interface's
    /// thread, with the session held: it never waits for anything slow.
    fn stroke(&self, brush: &BrushSettings, start: &EngineStart) -> Option<EngineStroke>;
}
