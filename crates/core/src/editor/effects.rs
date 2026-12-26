//! The editor's effects: the Effects card's rows for the layer the Properties panel shows (the
//! selected drawing layer, or its row, or the paper's row), adding, hiding, reordering and deleting
//! effects (each one undo step), the Add Effect page's groups, and the selected effect's settings
//! card with what each control changes. A setting with keys is keyed at the current frame, as
//! other properties are.

use crate::editor::Step;
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::effects::turbulence::{self, EvolutionMode};
use tooncraft_engine::effects::{self, Effect, EffectKind, Operation, StrokeAlign};
use tooncraft_engine::keyframes::{self, FLOAT, INT, KeyValue, RGB, RGBA};
use tooncraft_engine::project::Id;

use super::Editor;

/// One row of the Effects card.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EffectInfo {
    pub id: u64,
    pub name: String,
    /// Its record kind (see [`effect_groups`]), for its badge.
    pub kind: i64,
    pub visible: bool,
    pub selected: bool,
    /// Selected beside the selected one (swiped in to the right).
    pub secondary: bool,
}

/// One effect the Add Effect page lists.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EffectChoice {
    pub kind: i64,
    pub name: String,
    /// Whether it can be added to the layer shown now (one rig a layer; a kind the layer doesn't
    /// take at all isn't listed).
    pub available: bool,
}

/// A group of the Add Effect page.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EffectGroup {
    pub title: String,
    pub items: Vec<EffectChoice>,
}

/// The Add Effect page's groups, in order.
const GROUPS: [(&str, &[i64]); 4] = [
    (
        "Filters",
        &[
            effects::GAUSSIAN_BLUR,
            effects::ADJUSTMENTS,
            effects::PIXELATE,
            effects::CHROMA_KEY,
            effects::SHARPNESS,
            effects::HALFTONE,
            effects::TURBULENT_DISPLACE,
        ],
    ),
    ("Rigging", &[effects::BONES, effects::MESH, effects::PERSPECTIVE, effects::WARP]),
    ("Layer Styles", &[effects::STROKE, effects::DROP_SHADOW]),
    ("Property Modifiers", &[effects::NOISE, effects::ORIENT, effects::SPIN, effects::PARALLAX]),
];

/// A control of an effect's settings card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum EffectControl {
    Radius,
    ClipToBounds,
    Colour,
    OffsetX,
    OffsetY,
    GlobalSpace,
    PixelSize,
    PivotX,
    PivotY,
    Threshold,
    Feathering,
    Hue,
    Saturation,
    Brightness,
    Contrast,
    Sharpness,
    Size,
    Rotation,
    Bleed,
    Width,
    Alignment,
    AntiAliasing,
    Speed,
    Clockwise,
    Depth,
    Target,
    Operation,
    MinValue,
    MaxValue,
    Seed,
    /// A Turbulent Displace's own: Intensity, Complexity, the Evolution card's rows and its
    /// Animation Mode (it shares Size, the offsets, Seed and Anti-Aliasing).
    Intensity,
    Complexity,
    Evolution,
    EvolutionCycle,
    FramesPerEvolution,
    AnimationMode,
    /// A path layer's cards (see `paths`).
    PathFill,
    PathStroke,
    PathStrokeWidth,
    PathAlignment,
    PathCap,
    PathJoin,
    PathStartTrim,
    PathEndTrim,
    PathCornerRadius,
    /// A text layer's cards (see `text`).
    TextTypeface,
    TextStyle,
    TextFontSize,
    TextColor,
    TextStrokeColor,
    TextStrokeWidth,
    TextAlignment,
    TextLineSpacing,
    TextLetterSpacing,
    TextEndTrim,
    /// The camera's cards (see `camera`).
    CameraWidth,
    CameraHeight,
    CameraDarkening,
    CameraAlwaysDarken,
    CameraResetParallax,
    /// A rig's cards (see `bone_cards`): the warning's button and the targets it names, the Bone
    /// card's, the Constraints card's, the hierarchy page's row and the vector handles' mode.
    BoneFeedbackLoop,
    BoneAffectedTargets,
    BoneName,
    BoneStrength,
    BoneRotationLimits,
    BoneMinRotation,
    BoneMaxRotation,
    BoneIndependentRotation,
    BoneIkTarget,
    BoneIgnoredByIk,
    BoneMaxIkStretching,
    BoneHierarchy,
    BoneBindings,
    BoneVectorSkinning,
    /// The Edit Guides page's (see `guides`): the guide's switch, kind, spacing, opacity and
    /// colours, its modes, Drawing Assist, the ruler's switch, Handle Snapping and Reset.
    GuidesEnabled,
    GuideType,
    GuideSize,
    GuideOpacity,
    GuideColour,
    GuideColour2,
    GuideColour3,
    GuidePerspectiveMode,
    GuideSymmetryMode,
    GuideRotationalSymmetry,
    GuideAssist,
    RulerEnabled,
    RulerType,
    RulerColour,
    GuideHandleSnapping,
    GuideReset,
    /// The Liquify popover's (see `liquify`): its filter, the session's intensity and Reset.
    LiquifyFilter,
    LiquifyIntensity,
    LiquifyReset,
    /// The mesh tool's add popover's (see `mesh_tool`): Point Spacing and Generate Mesh.
    MeshSpacing,
    MeshGenerate,
    /// The Crop card's rectangle (whole pixels) and buttons, while cropping.
    CropX,
    CropY,
    CropWidth,
    CropHeight,
    CropReset,
    CropApply,
    /// The paper's cards (see `paper`): its colour, Infinite Background and Include in Symbols.
    PaperColour,
    PaperInfinite,
    PaperInSymbols,
}

/// Whose colour the colour picker edits while a well is open: an effect's (of the row or the
/// drawing layer), a path layer's fill or stroke, or a text layer's colour or stroke colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Well {
    Effect {
        row: bool,
        id: Id,
    },
    Path {
        id: Id,
        stroke: bool,
    },
    Text {
        id: Id,
        stroke: bool,
    },
    /// The chosen guide's colour `slot` (the perspective's: one a vanishing point).
    Guide {
        slot: usize,
    },
    /// Frame marker `index`'s colour (in the scene's list).
    Marker {
        index: u32,
    },
    /// The open clip's paper.
    Paper,
}

/// What a settings row shows.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum EffectRowKind {
    /// A slider from `min` to `max` at `value`, its value written out as `text`; a bipolar one
    /// fills from its middle.
    Slider {
        value: f32,
        min: f32,
        max: f32,
        text: String,
        bipolar: bool,
        /// What a number typed into the value's field counts in.
        unit: crate::chrome::slider::ValueUnit,
    },
    Toggle {
        on: bool,
    },
    /// A colour well (straight alpha); `alpha` says whether its picker offers alpha; `stops` a
    /// gradient's (drawn evenly spaced across the well at 45°, the colour then its first stop's),
    /// none for one colour.
    Colour {
        r: f32,
        g: f32,
        b: f32,
        a: f32,
        alpha: bool,
        stops: Vec<super::gradients::GradientStopView>,
    },
    /// A list to pick from, showing the picked one.
    Choice {
        options: Vec<String>,
        chosen: u32,
    },
    /// A number typed in.
    Number {
        value: f32,
        text: String,
    },
    /// Numbers typed in side by side, each field labelled inside on its left (as the Transform
    /// card's).
    Fields {
        fields: Vec<super::camera::FieldInfo>,
    },
    /// Text typed in, shown plainly at the row's right (`editable` false: only shown).
    Text {
        text: String,
        editable: bool,
    },
    /// A row that pushes a page of its own over the panel: its label and a chevron.
    Link,
    /// A button across the row, filled with `fill`, its label in `ink` (`0xRRGGBB`).
    Button {
        fill: u32,
        ink: u32,
    },
}

/// One row of an effect's settings card.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EffectRow {
    pub control: EffectControl,
    pub label: String,
    pub kind: EffectRowKind,
    /// Its height: 63 for a slider, 50 for a button, 47 for the others.
    pub height: f32,
}

/// The selected effect's settings card.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EffectCard {
    pub id: u64,
    pub title: String,
    pub rows: Vec<EffectRow>,
}

/// How a slider's value is written.
#[derive(Clone, Copy)]
pub(super) enum Format {
    /// Pixels with up to this many decimals.
    Px(usize),
    /// A share as a percentage, with up to this many decimals.
    Percent(usize),
    /// Radians as degrees.
    Angle,
    /// Turns a second.
    Turns,
    Whole,
    /// A plain number with up to this many decimals.
    Plain(usize),
    /// A plain number with exactly this many decimals.
    Fixed(usize),
}

fn decimals(v: f32, most: usize) -> String {
    let s = format!("{v:.most$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_owned() } else { s }
}

pub(super) fn text(v: f32, f: Format) -> String {
    match f {
        Format::Px(d) => format!("{}px", decimals(v, d)),
        Format::Percent(d) => format!("{}%", decimals(v * 100.0, d)),
        Format::Angle => format!("{}°", decimals(v.to_degrees(), 0)),
        Format::Turns => format!("{} turns per second", decimals(v, 1)),
        Format::Whole => format!("{}", v.round() as i64),
        Format::Plain(d) => decimals(v, d),
        Format::Fixed(d) => format!("{v:.d$}"),
    }
}

/// What a number typed into a slider written as `f` counts in.
fn unit(f: Format) -> crate::chrome::slider::ValueUnit {
    use crate::chrome::slider::ValueUnit as U;
    match f {
        Format::Px(_) => U::Pixels,
        Format::Percent(_) => U::Percent,
        Format::Angle => U::Degrees,
        Format::Turns | Format::Whole | Format::Plain(_) | Format::Fixed(_) => U::Plain,
    }
}

pub(super) fn slider(control: EffectControl, label: &str, v: f32, (min, max): (f32, f32), f: Format) -> EffectRow {
    let kind = EffectRowKind::Slider { value: v, min, max, text: text(v, f), bipolar: min < 0.0, unit: unit(f) };
    EffectRow { control, label: label.to_owned(), kind, height: crate::chrome::cards::SLIDER_ROW }
}

pub(super) fn row(control: EffectControl, label: &str, kind: EffectRowKind) -> EffectRow {
    EffectRow { control, label: label.to_owned(), kind, height: crate::chrome::cards::CARD_ROW }
}

pub(super) fn button(control: EffectControl, label: &str, fill: u32, ink: u32) -> EffectRow {
    EffectRow { control, label: label.to_owned(), kind: EffectRowKind::Button { fill, ink }, height: 50.0 }
}

pub(super) fn colour(control: EffectControl, label: &str, c: Rgba, alpha: bool) -> EffectRow {
    row(control, label, EffectRowKind::Colour { r: c.r, g: c.g, b: c.b, a: c.a, alpha, stops: Vec::new() })
}

/// The rows of the card of an effect whose settings at the frame shown are `k`.
fn rows(k: &EffectKind) -> Vec<EffectRow> {
    use EffectControl as C;
    let px = Format::Px(0);
    let pc = Format::Percent(0);
    let toggle = |c: C, label: &str, on: bool| row(c, label, EffectRowKind::Toggle { on });
    match k {
        EffectKind::GaussianBlur { radius, clip_to_bounds } => vec![
            slider(C::Radius, "Blur Radius", *radius, (0.0, 256.0), px),
            toggle(C::ClipToBounds, "Clip to Bounds", *clip_to_bounds),
        ],
        EffectKind::DropShadow { radius, colour: c, opacity, offset, global } => vec![
            slider(C::Radius, "Blur Radius", *radius, (0.0, 256.0), px),
            colour(C::Colour, "Color", c.with_alpha(*opacity), true),
            slider(C::OffsetX, "Offset X", offset.x, (-64.0, 64.0), px),
            slider(C::OffsetY, "Offset Y", offset.y, (-64.0, 64.0), px),
            toggle(C::GlobalSpace, "In Global Space", *global),
        ],
        EffectKind::Pixelate { cell_size, pivot } => vec![
            slider(C::PixelSize, "Pixel Size", *cell_size as f32, (1.0, 256.0), px),
            slider(C::PivotX, "Pivot X", pivot.x, (0.0, 1.0), pc),
            slider(C::PivotY, "Pivot Y", pivot.y, (0.0, 1.0), pc),
        ],
        EffectKind::ChromaKey { colour: c, threshold, feathering } => vec![
            colour(C::Colour, "Key Color", *c, false),
            slider(C::Threshold, "Threshold", *threshold, (0.0, 1.0), pc),
            slider(C::Feathering, "Feathering", *feathering, (0.0, 1.0), pc),
        ],
        EffectKind::Adjustments { hue, saturation, brightness, contrast } => vec![
            slider(C::Hue, "Hue", *hue, (0.0, 1.0), pc),
            slider(C::Saturation, "Saturation", *saturation, (-1.0, 1.0), pc),
            slider(C::Brightness, "Brightness", *brightness, (-1.0, 1.0), pc),
            slider(C::Contrast, "Contrast", *contrast, (-1.0, 1.0), pc),
        ],
        EffectKind::Sharpness { amount } => vec![slider(C::Sharpness, "Sharpness", *amount, (0.0, 1.0), pc)],
        EffectKind::Halftone { size, rotation, bleed } => vec![
            slider(C::Size, "Size", *size, (4.0, 256.0), px),
            slider(C::Rotation, "Rotation", *rotation, (0.0, std::f32::consts::FRAC_PI_2), Format::Angle),
            slider(C::Bleed, "Bleed", *bleed, (0.0, 1.0), pc),
        ],
        EffectKind::TurbulentDisplace(t) => turbulence_rows(t),
        EffectKind::Stroke { width, align, colour: c, anti_alias } => vec![
            slider(C::Width, "Width", *width, (0.0, 100.0), Format::Px(1)),
            row(
                C::Alignment,
                "Alignment",
                EffectRowKind::Choice {
                    options: STROKE_ALIGNS.iter().map(|(_, l)| (*l).to_owned()).collect(),
                    chosen: STROKE_ALIGNS.iter().position(|(a, _)| a == align).unwrap_or(0) as u32,
                },
            ),
            colour(C::Colour, "Color", *c, true),
            toggle(C::AntiAliasing, "Anti-Aliasing", *anti_alias),
        ],
        EffectKind::Spin { speed, clockwise } => vec![
            slider(C::Speed, "Speed", *speed, (0.0, 5.0), Format::Turns),
            toggle(C::Clockwise, "Clockwise", *clockwise),
        ],
        EffectKind::Parallax { depth } => vec![slider(C::Depth, "Depth", *depth, (0.0, 1.0), Format::Percent(1))],
        EffectKind::Noise { target, operation, min, max, seed } => {
            let chosen = TARGETS.iter().position(|(c, _)| c == target).unwrap_or(2) as u32;
            vec![
                row(
                    C::Target,
                    "Target",
                    EffectRowKind::Choice { options: TARGETS.iter().map(|(_, l)| (*l).to_owned()).collect(), chosen },
                ),
                row(
                    C::Operation,
                    "Operation",
                    EffectRowKind::Choice {
                        options: vec!["Add".into(), "Multiply".into()],
                        chosen: u32::from(*operation == Operation::Multiply),
                    },
                ),
                row(C::MinValue, "Min Value", EffectRowKind::Number { value: *min, text: decimals(*min, 2) }),
                row(C::MaxValue, "Max Value", EffectRowKind::Number { value: *max, text: decimals(*max, 2) }),
                slider(C::Seed, "Seed", *seed as f32, (0.0, 4_294_967_296.0), Format::Whole),
            ]
        }
        // a rig's cards are its bones'; a mesh, a warp and a perspective have none; orient has no
        // settings
        EffectKind::Bones(_)
        | EffectKind::Orient
        | EffectKind::Mesh(_)
        | EffectKind::Warp(_)
        | EffectKind::Perspective(_)
        | EffectKind::Other { .. } => Vec::new(),
    }
}

/// A Turbulent Displace's rows, its three cards' one after another (see [`TURBULENCE_CARDS`]):
/// its sliders fill from their left end, the bipolar ones too.
fn turbulence_rows(t: &turbulence::Turbulence) -> Vec<EffectRow> {
    use EffectControl as C;
    let plain = |control, label: &str, v: f32, range: (f32, f32), f: Format| {
        let mut r = slider(control, label, v, range, f);
        if let EffectRowKind::Slider { bipolar, .. } = &mut r.kind {
            *bipolar = false;
        }
        r
    };
    let off = (-turbulence::OFFSET, turbulence::OFFSET);
    let whole = |(a, b): (i64, i64)| (a as f32, b as f32);
    let chosen = EvolutionMode::LISTED.iter().position(|m| *m == t.mode).unwrap_or(1) as u32;
    vec![
        plain(C::Intensity, "Intensity", t.intensity, turbulence::INTENSITY, Format::Percent(0)),
        plain(C::Size, "Size", t.size, turbulence::SIZE, Format::Whole),
        plain(C::OffsetX, "Offset X", t.offset.x, off, Format::Px(0)),
        plain(C::OffsetY, "Offset Y", t.offset.y, off, Format::Px(0)),
        plain(C::Complexity, "Complexity", t.complexity, turbulence::COMPLEXITY, Format::Whole),
        plain(C::Seed, "Seed", t.seed as f32, whole(turbulence::SEED), Format::Whole),
        plain(C::Evolution, "Evolution", t.evolution, turbulence::EVOLUTION, Format::Fixed(2)),
        plain(C::EvolutionCycle, "Evolution Cycle Length", t.cycle as f32, whole(turbulence::CYCLE), Format::Whole),
        plain(
            C::FramesPerEvolution,
            "Frames per Evolution",
            t.frames_per_step as f32,
            whole(turbulence::FRAMES_PER_STEP),
            Format::Whole,
        ),
        row(
            C::AnimationMode,
            "Animation Mode",
            EffectRowKind::Choice {
                options: EvolutionMode::LISTED.iter().map(|m| m.label().to_owned()).collect(),
                chosen,
            },
        ),
        row(C::AntiAliasing, "Anti-Aliasing", EffectRowKind::Toggle { on: t.anti_alias }),
    ]
}

/// How many of a Turbulent Displace's rows each of its cards holds: the titled one (the field),
/// then two untitled ones (its evolution; anti-aliasing).
const TURBULENCE_CARDS: [usize; 3] = [6, 4, 1];

/// A stroke's alignments in its list's order (outside first) and their names.
const STROKE_ALIGNS: [(StrokeAlign, &str); 3] =
    [(StrokeAlign::Outside, "Outside"), (StrokeAlign::Center, "Center"), (StrokeAlign::Inside, "Inside")];

/// The properties a noise can change on a drawing layer: channel and name.
const TARGETS: [(&str, &str); 6] = [
    (keyframes::POSITION, "Position"),
    (keyframes::POSITION_X, "Position X"),
    (keyframes::POSITION_Y, "Position Y"),
    (keyframes::ROTATION, "Rotation"),
    (keyframes::SCALE_X, "Scale X"),
    (keyframes::SCALE_Y, "Scale Y"),
];

/// The channel a control's value is keyed on, and its kind of value.
fn channel(k: &EffectKind, c: EffectControl) -> Option<(&'static str, u8)> {
    use EffectControl as C;
    Some(match (k, c) {
        (EffectKind::GaussianBlur { .. } | EffectKind::DropShadow { .. }, C::Radius) => ("ra", FLOAT),
        (EffectKind::DropShadow { .. }, C::OffsetX) => ("os.x", FLOAT),
        (EffectKind::DropShadow { .. }, C::OffsetY) => ("os.y", FLOAT),
        (EffectKind::Pixelate { .. }, C::PixelSize) => ("cs", INT),
        (EffectKind::ChromaKey { .. }, C::Threshold) => ("t", FLOAT),
        (EffectKind::ChromaKey { .. }, C::Feathering) => ("f", FLOAT),
        (EffectKind::Adjustments { .. }, C::Hue) => ("h", FLOAT),
        (EffectKind::Adjustments { .. }, C::Saturation) => ("sa", FLOAT),
        (EffectKind::Adjustments { .. }, C::Brightness) => ("b", FLOAT),
        (EffectKind::Adjustments { .. }, C::Contrast) => ("c", FLOAT),
        (EffectKind::Sharpness { .. }, C::Sharpness) => ("sh", FLOAT),
        (EffectKind::Halftone { .. }, C::Size) => ("cs", FLOAT),
        (EffectKind::Halftone { .. }, C::Rotation) => ("ro", FLOAT),
        (EffectKind::Halftone { .. }, C::Bleed) => ("bl", FLOAT),
        (EffectKind::TurbulentDisplace(_), C::Intensity) => ("i", FLOAT),
        (EffectKind::TurbulentDisplace(_), C::Size) => ("s", FLOAT),
        (EffectKind::TurbulentDisplace(_), C::OffsetX) => ("o.x", FLOAT),
        (EffectKind::TurbulentDisplace(_), C::OffsetY) => ("o.y", FLOAT),
        (EffectKind::Stroke { .. }, C::Width) => ("sw", FLOAT),
        (EffectKind::Noise { .. }, C::MinValue) => ("min", FLOAT),
        (EffectKind::Noise { .. }, C::MaxValue) => ("max", FLOAT),
        (EffectKind::Spin { .. }, C::Speed) => ("sp", FLOAT),
        (EffectKind::DropShadow { .. } | EffectKind::ChromaKey { .. }, C::Colour) => ("co", RGB),
        (EffectKind::Stroke { .. }, C::Colour) => ("co", RGBA),
        _ => return None,
    })
}

/// `k` with control `c` set to number `v` (kept within the slider's range); false when `c`
/// isn't one of its numbers.
fn set_number(k: &mut EffectKind, c: EffectControl, v: f32) -> bool {
    use EffectControl as C;
    let v = if v.is_finite() { v } else { return false };
    match (k, c) {
        (EffectKind::GaussianBlur { radius, .. } | EffectKind::DropShadow { radius, .. }, C::Radius) => {
            *radius = v.clamp(0.0, 256.0)
        }
        (EffectKind::DropShadow { offset, .. }, C::OffsetX) => offset.x = v.clamp(-64.0, 64.0),
        (EffectKind::DropShadow { offset, .. }, C::OffsetY) => offset.y = v.clamp(-64.0, 64.0),
        (EffectKind::Pixelate { cell_size, .. }, C::PixelSize) => *cell_size = v.round().clamp(1.0, 256.0) as i64,
        (EffectKind::Pixelate { pivot, .. }, C::PivotX) => pivot.x = v.clamp(0.0, 1.0),
        (EffectKind::Pixelate { pivot, .. }, C::PivotY) => pivot.y = v.clamp(0.0, 1.0),
        (EffectKind::ChromaKey { threshold, .. }, C::Threshold) => *threshold = v.clamp(0.0, 1.0),
        (EffectKind::ChromaKey { feathering, .. }, C::Feathering) => *feathering = v.clamp(0.0, 1.0),
        (EffectKind::Adjustments { hue, .. }, C::Hue) => *hue = v.clamp(0.0, 1.0),
        (EffectKind::Adjustments { saturation, .. }, C::Saturation) => *saturation = v.clamp(-1.0, 1.0),
        (EffectKind::Adjustments { brightness, .. }, C::Brightness) => *brightness = v.clamp(-1.0, 1.0),
        (EffectKind::Adjustments { contrast, .. }, C::Contrast) => *contrast = v.clamp(-1.0, 1.0),
        (EffectKind::Sharpness { amount }, C::Sharpness) => *amount = v.clamp(0.0, 1.0),
        (EffectKind::Halftone { size, .. }, C::Size) => *size = v.clamp(4.0, 256.0),
        (EffectKind::Halftone { rotation, .. }, C::Rotation) => *rotation = v.clamp(0.0, std::f32::consts::FRAC_PI_2),
        (EffectKind::Halftone { bleed, .. }, C::Bleed) => *bleed = v.clamp(0.0, 1.0),
        (EffectKind::TurbulentDisplace(t), c) => {
            let whole = |(a, b): (i64, i64)| v.round().clamp(a as f32, b as f32) as i64;
            match c {
                C::Intensity => t.intensity = v,
                C::Size => t.size = v,
                C::OffsetX => t.offset.x = v,
                C::OffsetY => t.offset.y = v,
                C::Complexity => t.complexity = v,
                C::Seed => t.seed = whole(turbulence::SEED),
                C::Evolution => t.evolution = v,
                C::EvolutionCycle => t.cycle = whole(turbulence::CYCLE),
                C::FramesPerEvolution => t.frames_per_step = whole(turbulence::FRAMES_PER_STEP),
                _ => return false,
            }
            *t = t.clone().clamped();
        }
        (EffectKind::Stroke { width, .. }, C::Width) => *width = v.clamp(0.0, 100.0),
        (EffectKind::Spin { speed, .. }, C::Speed) => *speed = v.clamp(0.0, 5.0),
        (EffectKind::Parallax { depth }, C::Depth) => *depth = v.clamp(0.0, 1.0),
        (EffectKind::Noise { min, .. }, C::MinValue) => *min = v,
        (EffectKind::Noise { max, .. }, C::MaxValue) => *max = v,
        (EffectKind::Noise { seed, .. }, C::Seed) => *seed = v.round().clamp(0.0, 4_294_967_296.0) as i64,
        _ => return false,
    }
    true
}

/// The value control `c` keys: a number, or a colour for colour wells.
fn key_value(k: &EffectKind, c: EffectControl) -> Option<KeyValue> {
    use EffectControl as C;
    let rgb = |c: Rgba| KeyValue::Other(serde_json::json!({"r": c.r, "g": c.g, "b": c.b}));
    Some(match (k, c) {
        (EffectKind::GaussianBlur { radius, .. } | EffectKind::DropShadow { radius, .. }, C::Radius) => {
            KeyValue::Float(*radius)
        }
        (EffectKind::DropShadow { offset, .. }, C::OffsetX) => KeyValue::Float(offset.x),
        (EffectKind::DropShadow { offset, .. }, C::OffsetY) => KeyValue::Float(offset.y),
        (EffectKind::Pixelate { cell_size, .. }, C::PixelSize) => KeyValue::Int(*cell_size),
        (EffectKind::ChromaKey { threshold, .. }, C::Threshold) => KeyValue::Float(*threshold),
        (EffectKind::ChromaKey { feathering, .. }, C::Feathering) => KeyValue::Float(*feathering),
        (EffectKind::Adjustments { hue, .. }, C::Hue) => KeyValue::Float(*hue),
        (EffectKind::Adjustments { saturation, .. }, C::Saturation) => KeyValue::Float(*saturation),
        (EffectKind::Adjustments { brightness, .. }, C::Brightness) => KeyValue::Float(*brightness),
        (EffectKind::Adjustments { contrast, .. }, C::Contrast) => KeyValue::Float(*contrast),
        (EffectKind::Sharpness { amount }, C::Sharpness) => KeyValue::Float(*amount),
        (EffectKind::Halftone { size, .. }, C::Size) => KeyValue::Float(*size),
        (EffectKind::Halftone { rotation, .. }, C::Rotation) => KeyValue::Float(*rotation),
        (EffectKind::Halftone { bleed, .. }, C::Bleed) => KeyValue::Float(*bleed),
        (EffectKind::TurbulentDisplace(t), C::Intensity) => KeyValue::Float(t.intensity),
        (EffectKind::TurbulentDisplace(t), C::Size) => KeyValue::Float(t.size),
        (EffectKind::TurbulentDisplace(t), C::OffsetX) => KeyValue::Float(t.offset.x),
        (EffectKind::TurbulentDisplace(t), C::OffsetY) => KeyValue::Float(t.offset.y),
        (EffectKind::Stroke { width, .. }, C::Width) => KeyValue::Float(*width),
        (EffectKind::Noise { min, .. }, C::MinValue) => KeyValue::Float(*min),
        (EffectKind::Noise { max, .. }, C::MaxValue) => KeyValue::Float(*max),
        (EffectKind::Spin { speed, .. }, C::Speed) => KeyValue::Float(*speed),
        (EffectKind::DropShadow { colour, .. } | EffectKind::ChromaKey { colour, .. }, C::Colour) => rgb(*colour),
        (EffectKind::Stroke { colour: c, .. }, C::Colour) => {
            KeyValue::Other(serde_json::json!({"r": c.r, "g": c.g, "b": c.b, "a": c.a}))
        }
        _ => return None,
    })
}

/// What a row shown in the Effects card is, for what it takes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Host {
    /// A drawing layer, or a row of drawings or a group.
    Plain,
    Camera,
    TransformLayer,
    /// The paper's row.
    Paper,
}

/// Whether a layer of the kind shown (`row`: a row, else a drawing layer; `host`: what the row
/// is) takes effects of `kind` at all: the camera only the modifiers that move it, a transform
/// layer those and Parallax, the paper every kind, other rows everything else.
fn accepts(kind: i64, row: bool, host: Host) -> bool {
    let modifier_of_points = [effects::NOISE, effects::ORIENT, effects::SPIN].contains(&kind);
    match host {
        Host::Camera if row => modifier_of_points,
        Host::TransformLayer if row => modifier_of_points || kind == effects::PARALLAX,
        Host::Paper if row => true,
        _ => !(row && modifier_of_points),
    }
}

/// Whether an effect of `kind` can go on the layer shown (see [`accepts`]) holding `list`: one
/// rig a layer.
fn addable(kind: i64, row: bool, camera: Host, list: &[Effect]) -> bool {
    let unmade = matches!(EffectKind::new(kind), EffectKind::Other { .. });
    let bones = kind == effects::BONES;
    let second_bones = bones && list.iter().any(|e| e.kind.file_kind() == effects::BONES);
    accepts(kind, row, camera) && !unmade && !second_bones
}

impl Editor {
    /// The frame of the layer shown that its effects' keys count in: from 0 at its drawing's
    /// first frame, or at the scene's for a row.
    pub(super) fn effect_frame(&self, row: bool) -> i64 {
        let start = if row { 1 } else { self.current_drawing().map_or(1, |d| d.start) };
        i64::from(self.frame) - i64::from(start)
    }

    /// Whether the shown layer (`row`: the selected row) takes effects of `kind`.
    pub(super) fn takes_effect(&self, row: bool, kind: i64) -> bool {
        accepts(kind, row, self.effect_host())
    }

    /// What the selected row is, for the effects it takes.
    fn effect_host(&self) -> Host {
        match self.clip().and_then(|c| c.layers.get(self.layer)) {
            Some(r) if r.is_camera() => Host::Camera,
            Some(r) if r.is_transform_layer() => Host::TransformLayer,
            None if self.paper_selected() => Host::Paper,
            _ => Host::Plain,
        }
    }

    /// The effects of the layer shown: the selected row's (`row`; the paper's while its row is
    /// selected), else its drawing layer's.
    pub(super) fn effect_list(&self, row: bool) -> Option<&Vec<Effect>> {
        if row {
            let clip = self.clip()?;
            match clip.layers.get(self.layer) {
                Some(r) => Some(&r.effects),
                None => self.paper_selected().then_some(&clip.paper.effects),
            }
        } else {
            let i = self.selected_drawing_layer();
            self.current_drawing()?.layers.get(i).map(|l| &l.effects)
        }
    }

    pub(super) fn effect_list_mut(&mut self, row: bool) -> Option<&mut Vec<Effect>> {
        if row {
            let layer = self.layer;
            let clip = self.clip_mut()?;
            if layer == clip.layers.len() {
                return Some(&mut clip.paper.effects);
            }
            clip.layers.get_mut(layer).map(|r| &mut r.effects)
        } else {
            let i = self.selected_drawing_layer();
            self.current_drawing_mut()?.layers.get_mut(i).map(|l| &mut l.effects)
        }
    }

    /// The Effects card's rows for the layer shown (`row`: the selected row, else its drawing
    /// layer), in the order they run.
    pub fn effects(&self, row: bool) -> Vec<EffectInfo> {
        self.effect_list(row).map_or_else(Vec::new, |list| {
            list.iter()
                .map(|e| EffectInfo {
                    id: e.id,
                    name: e.name.clone(),
                    kind: e.kind.file_kind(),
                    visible: e.visible,
                    selected: self.effect_pick == Some(e.id),
                    secondary: self.effect_beside(e.id),
                })
                .collect()
        })
    }

    /// The Add Effect page's groups for the layer shown.
    pub fn effect_groups(&self, row: bool) -> Vec<EffectGroup> {
        let none = Vec::new();
        let list = self.effect_list(row).unwrap_or(&none);
        let has_layer = self.effect_list(row).is_some();
        let camera = self.effect_host();
        // a kind the layer doesn't take isn't listed (nor a group left empty)
        GROUPS
            .iter()
            .map(|(title, kinds)| EffectGroup {
                title: (*title).to_owned(),
                items: kinds
                    .iter()
                    .filter(|&&kind| accepts(kind, row, camera))
                    .map(|&kind| EffectChoice {
                        kind,
                        name: effects::default_name(kind).to_owned(),
                        available: has_layer && addable(kind, row, camera, list),
                    })
                    .collect(),
            })
            .filter(|g| !g.items.is_empty())
            .collect()
    }

    /// Adds an effect of `kind` after the layer's others and selects it: one undo step. A rig
    /// picks the bone tool to lay its bones.
    pub fn add_effect(&mut self, row: bool, kind: i64) -> bool {
        let camera = self.effect_host();
        let ok = self.effect_list(row).is_some_and(|list| addable(kind, row, camera, list));
        if !ok {
            return false;
        }
        let id = self.project.new_id();
        let done = self.step(Step::NewEffect, |e| match e.effect_list_mut(row) {
            Some(list) => {
                list.push(Effect::new(id, kind));
                true
            }
            None => false,
        });
        if done {
            self.set_effect_pick(Some(id));
            // effects turned on and a tool hiding them put down, so the effect shows at once (a
            // rig or a mesh then takes up its own tool)
            self.show_effects_for_pick();
            self.effect_tool_picked();
        }
        done
    }

    /// Whether one of the effects of the tab shown (`row`: the row's) is picked: the Properties
    /// panel then shows only the Effects card and that effect's own cards (none for an effect with
    /// no settings), the Blending and Transform cards and the rest coming back once none is.
    pub fn effect_picked(&self, row: bool) -> bool {
        self.effects(row).iter().any(|e| e.selected)
    }

    /// Whether effect `id` is on a row, a drawing layer or the paper of the open clip.
    pub(super) fn has_effect(&self, id: Id) -> bool {
        self.effect_anywhere(id).is_some()
    }

    /// Effect `id`, on whatever row, drawing layer or paper of the open clip it is.
    pub(super) fn effect_anywhere(&self, id: Id) -> Option<&Effect> {
        let c = self.clip()?;
        let rows = c.layers.iter().flat_map(|r| r.effects.iter());
        let layers = c.layers.iter().flat_map(|r| &r.drawings).flat_map(|d| &d.layers).flat_map(|l| l.effects.iter());
        c.paper.effects.iter().chain(rows).chain(layers).find(|e| e.id == id)
    }

    /// Selects effect `id` (its settings card shows), or none. A rig picks the bone tool (which
    /// gives way to the transform tool once no rig is selected).
    pub fn select_effect(&mut self, id: Option<Id>) {
        if self.effect_pick != id {
            self.set_effect_pick(id);
            // an effect picked turns effects on and puts a tool hiding them down, so it shows (a
            // rig or a mesh then takes up its own tool)
            if id.is_some() {
                self.show_effects_for_pick();
            }
            self.effect_tool_picked();
            self.changed();
        }
    }

    /// Selects effect `id` (or none); another effect selected lets keyframe mode's selected rows go
    /// (the selected keys stay), and the effects selected beside the old one.
    pub(super) fn set_effect_pick(&mut self, id: Option<Id>) {
        if self.effect_pick != id {
            self.effect_pick = id;
            self.gave_way = None;
            self.secondary_effects.clear();
            self.key_pick.row = None;
            self.key_pick.header = false;
            self.key_pick.rows.clear();
            self.key_pick.headers.clear();
        }
    }

    /// Changes effect `id` of the layer shown by `f`: one undo step (a slider's moves merge).
    fn change_effect(
        &mut self,
        row: bool,
        id: Id,
        key: &'static str,
        f: impl FnOnce(&mut Effect, i64) -> bool,
    ) -> bool {
        self.change_effect_part(row, id, (key, 0), f)
    }

    /// [`Editor::change_effect`] of one `control`: its moves merge with its own only.
    fn change_control(
        &mut self,
        row: bool,
        id: Id,
        key: &'static str,
        control: EffectControl,
        f: impl FnOnce(&mut Effect, i64) -> bool,
    ) -> bool {
        self.change_effect_part(row, id, (key, control as u64 + 1), f)
    }

    fn change_effect_part(
        &mut self,
        row: bool,
        id: Id,
        (what, part): (&'static str, u64),
        f: impl FnOnce(&mut Effect, i64) -> bool,
    ) -> bool {
        let local = self.effect_frame(row);
        self.step_merging(Step::EffectSetting, super::MergeKey { what, id, part }, |e| {
            let Some(list) = e.effect_list_mut(row) else { return false };
            let Some(effect) = list.iter_mut().find(|x| x.id == id) else { return false };
            f(effect, local)
        })
    }

    /// Shows or hides effect `id`.
    pub fn set_effect_visible(&mut self, row: bool, id: Id, visible: bool) -> bool {
        self.change_effect(row, id, "effect visible", |e, _| {
            let changed = e.visible != visible;
            e.visible = visible;
            changed
        })
    }

    /// Moves the effect at `from` to `to` in the layer's list: one undo step.
    pub fn move_effect(&mut self, row: bool, from: usize, to: usize) -> bool {
        self.step(Step::EffectOrder, |e| {
            let Some(list) = e.effect_list_mut(row) else { return false };
            if from == to || from >= list.len() || to >= list.len() {
                return false;
            }
            let moved = list.remove(from);
            list.insert(to, moved);
            true
        })
    }

    /// Deletes effect `id`: one undo step. The effects selected beside the selected one are
    /// dropped.
    pub fn delete_effect(&mut self, row: bool, id: Id) -> bool {
        let done = self.step(Step::EffectDeleted, |e| {
            let Some(list) = e.effect_list_mut(row) else { return false };
            let before = list.len();
            list.retain(|x| x.id != id);
            list.len() != before
        });
        if done {
            self.secondary_effects.clear();
            if self.effect_pick == Some(id) {
                self.set_effect_pick(None);
            }
        }
        done
    }

    /// The selected effect's settings card (its values at the current frame), if it is on the
    /// layer shown.
    pub fn effect_card(&self, row: bool) -> Option<EffectCard> {
        let id = self.effect_pick?;
        let e = self.effect_list(row)?.iter().find(|x| x.id == id)?;
        // a mesh, a warp and a perspective have no settings card (they are edited on the canvas), nor
        // has orient (it has no settings)
        if matches!(e.kind, EffectKind::Mesh(_) | EffectKind::Warp(_) | EffectKind::Perspective(_) | EffectKind::Orient)
        {
            return None;
        }
        let mut rows = rows(&e.at(self.effect_frame(row)));
        // a noise on the paper: no property of the paper's it can change (its colour isn't a number)
        if row && self.paper_selected() {
            for r in rows.iter_mut().filter(|r| r.control == EffectControl::Target) {
                r.kind = EffectRowKind::Choice { options: Vec::new(), chosen: 0 };
            }
        }
        Some(EffectCard { id, title: e.name.clone(), rows })
    }

    /// The selected effect's settings cards, if it is on the layer shown: its card, or a rig's
    /// cards (see `bone_cards`).
    pub fn effect_cards(&self, row: bool) -> Vec<EffectCard> {
        let rig = self.effect_pick.and_then(|id| self.effect_list(row)?.iter().find(|x| x.id == id));
        match rig {
            Some(e) if matches!(e.kind, EffectKind::Bones(_)) => self.bone_cards(),
            // a Turbulent Displace's rows over its three cards, the first titled
            Some(e) if matches!(e.kind, EffectKind::TurbulentDisplace(_)) => {
                let Some(card) = self.effect_card(row) else { return Vec::new() };
                let mut rows = card.rows.into_iter();
                TURBULENCE_CARDS
                    .iter()
                    .enumerate()
                    .map(|(i, n)| EffectCard {
                        id: card.id,
                        title: if i == 0 { card.title.clone() } else { String::new() },
                        rows: rows.by_ref().take(*n).collect(),
                    })
                    .collect()
            }
            _ => self.effect_card(row).into_iter().collect(),
        }
    }

    /// Row `control` of settings card `id`, wherever it shows: the selected effect's cards (of the
    /// selected row's when `row`), the camera's, a path or text layer's, the Edit Guides and crop
    /// pages', the Liquify popover's and the mesh tool's. None when no card shown has it.
    pub fn card_row(&self, row: bool, id: Id, control: EffectControl) -> Option<EffectRow> {
        let mut cards = self.effect_cards(row);
        cards.extend(self.camera_cards());
        cards.extend(self.path_cards());
        cards.extend(self.text_cards());
        cards.extend(self.guide_cards());
        cards.extend(self.crop_cards());
        cards.extend(self.paper_cards());
        if self.liquify_shown() {
            cards.push(self.liquify_card());
        }
        if self.mesh_bar().is_some() {
            cards.push(self.mesh_card());
        }
        cards.into_iter().filter(|c| c.id == id).flat_map(|c| c.rows).find(|r| r.control == control)
    }

    /// Sets a number of effect `id`'s settings (a slider or a typed number), keyed at the
    /// current frame where that setting has keys.
    pub fn set_effect_number(&mut self, row: bool, id: Id, control: EffectControl, value: f32) -> bool {
        if super::crop::is_crop_control(control) {
            return self.set_crop_number(control, value);
        }
        if super::liquify::is_liquify_control(control) {
            return self.set_liquify_number(control, value);
        }
        if super::mesh_tool::is_mesh_control(control) {
            return self.set_mesh_number(control, value);
        }
        if super::guides::is_guide_control(control) {
            return self.set_guide_number(control, value);
        }
        if super::bone_cards::is_bone_control(control) {
            return self.set_bone_number(control, value);
        }
        if super::camera::is_camera_control(control) {
            return self.set_camera_number(control, value);
        }
        if super::paths::is_path_control(control) {
            return self.set_path_number(control, value);
        }
        if super::text::is_text_control(control) {
            return self.set_text_number(control, value);
        }
        self.change_control(row, id, "effect number", control, |e, local| {
            let mut now = e.at(local);
            if !set_number(&mut now, control, value) {
                return false;
            }
            keyed_or_plain(e, &now, control, local, |kind| {
                set_number(kind, control, value);
            })
        })
    }

    /// Sets a switch of effect `id`'s settings.
    pub fn set_effect_flag(&mut self, row: bool, id: Id, control: EffectControl, on: bool) -> bool {
        use EffectControl as C;
        if super::guides::is_guide_control(control) {
            return self.set_guide_flag(control, on);
        }
        if super::bone_cards::is_bone_control(control) {
            return self.set_bone_flag(control, on);
        }
        if super::camera::is_camera_control(control) {
            return self.set_camera_flag(control, on);
        }
        if super::paper::is_paper_control(control) {
            return self.set_paper_flag(control, on);
        }
        self.change_control(row, id, "effect flag", control, |e, _| {
            let flag = match (&mut e.kind, control) {
                (EffectKind::GaussianBlur { clip_to_bounds, .. }, C::ClipToBounds) => clip_to_bounds,
                (EffectKind::DropShadow { global, .. }, C::GlobalSpace) => global,
                (EffectKind::Stroke { anti_alias, .. }, C::AntiAliasing) => anti_alias,
                (EffectKind::TurbulentDisplace(t), C::AntiAliasing) => &mut t.anti_alias,
                (EffectKind::Spin { clockwise, .. }, C::Clockwise) => clockwise,
                _ => return false,
            };
            let changed = *flag != on;
            *flag = on;
            changed
        })
    }

    /// Picks option `index` of a list of effect `id`'s settings.
    pub fn choose_effect_option(&mut self, row: bool, id: Id, control: EffectControl, index: usize) -> bool {
        use EffectControl as C;
        if super::liquify::is_liquify_control(control) {
            return self.choose_liquify_option(control, index);
        }
        if super::guides::is_guide_control(control) {
            return self.choose_guide_option(control, index);
        }
        if super::bone_cards::is_bone_control(control) {
            return self.choose_bone_option(control, index);
        }
        if super::paths::is_path_control(control) {
            return self.choose_path_option(control, index);
        }
        if super::text::is_text_control(control) {
            return self.choose_text_option(control, index);
        }
        // a noise on the paper has no targets to pick
        if control == C::Target && row && self.paper_selected() {
            return false;
        }
        // each pick its own undo step (a list's picks don't merge as a slider's moves do)
        self.merging = None;
        self.change_effect(row, id, "effect option", |e, _| {
            let before = e.kind.clone();
            match (&mut e.kind, control) {
                (EffectKind::Stroke { align, .. }, C::Alignment) => {
                    let Some((a, _)) = STROKE_ALIGNS.get(index) else { return false };
                    *align = *a;
                }
                (EffectKind::Noise { operation, .. }, C::Operation) => {
                    *operation = if index == 1 { Operation::Multiply } else { Operation::Add }
                }
                (EffectKind::Noise { target, .. }, C::Target) => {
                    let Some((channel, _)) = TARGETS.get(index) else { return false };
                    *target = (*channel).to_owned();
                }
                (EffectKind::TurbulentDisplace(t), C::AnimationMode) => {
                    let Some(m) = EvolutionMode::LISTED.get(index) else { return false };
                    t.mode = *m;
                }
                _ => return false,
            }
            e.kind != before
        })
    }

    /// Sets the text of a row of effect `id`'s settings (a bone's name).
    pub fn set_effect_text(&mut self, _row: bool, _id: Id, control: EffectControl, text: &str) -> bool {
        super::bone_cards::is_bone_control(control) && self.set_bone_text(control, text)
    }

    /// A button of effect `id`'s settings tapped (the rig's warning).
    pub fn press_effect_button(&mut self, _row: bool, _id: Id, control: EffectControl) -> bool {
        if super::crop::is_crop_control(control) {
            return self.press_crop_button(control);
        }
        if super::liquify::is_liquify_control(control) {
            return self.press_liquify_button(control);
        }
        if super::mesh_tool::is_mesh_control(control) {
            return self.press_mesh_button(control);
        }
        if super::guides::is_guide_control(control) {
            return self.press_guide_button(control);
        }
        if control == EffectControl::CameraResetParallax {
            return self.reset_parallax_origin();
        }
        super::bone_cards::is_bone_control(control) && self.press_bone_button(control)
    }

    /// Sets a colour of effect `id`'s settings (straight alpha); a drop shadow's alpha is its
    /// opacity, a chroma key's is dropped.
    pub fn set_effect_colour(&mut self, row: bool, id: Id, control: EffectControl, c: Rgba) -> bool {
        if let Some(slot) = super::guides::colour_slot(control) {
            return self.set_guide_colour(slot, c);
        }
        if control == EffectControl::PaperColour {
            return self.set_paper_colour(c);
        }
        let c = c.clamped();
        self.change_control(row, id, "effect colour", control, |e, local| {
            if control != EffectControl::Colour {
                return false;
            }
            let set = move |kind: &mut EffectKind| match kind {
                EffectKind::DropShadow { colour, opacity, .. } => {
                    *colour = c.with_alpha(1.0);
                    *opacity = c.a;
                }
                EffectKind::ChromaKey { colour, .. } => *colour = c.with_alpha(1.0),
                EffectKind::Stroke { colour, .. } => *colour = c,
                _ => {}
            };
            let mut now = e.at(local);
            let before = now.clone();
            set(&mut now);
            if now == before {
                return false;
            }
            // a shadow's opacity has a channel of its own
            if let EffectKind::DropShadow { opacity, .. } = now
                && let Some(ch) = e.keyframes.channels.iter_mut().find(|ch| ch.id == "op" && !ch.keys.is_empty())
            {
                ch.set(local, KeyValue::Float(opacity), &tooncraft_engine::easing::Easing::default());
            }
            keyed_or_plain(e, &now, control, local, set)
        })
    }

    // ---- an effect's colour well, edited by the colour picker ----

    /// Whether the colour picker picks the tools' colour (not an effect's, a marker's, a guide's,
    /// a path's, a text's or the paper's).
    pub fn picks_tools_colour(&self) -> bool {
        self.colour_target.is_none()
    }

    /// Opens effect `id`'s colour well: the picker shows and changes its colour (straight alpha
    /// kept) until [`Editor::end_effect_colour`]. False when it has no colour.
    pub fn edit_effect_colour(&mut self, row: bool, id: Id) -> bool {
        let local = self.effect_frame(row);
        let colour =
            self.effect_list(row).and_then(|l| l.iter().find(|e| e.id == id)).and_then(|e| colour_of(&e.at(local)));
        let Some(c) = colour else { return false };
        let brush_hue = self.colour_target.map_or(self.hue, |(_, h)| h);
        self.colour_target = Some((Well::Effect { row, id }, brush_hue));
        let (h, s, _) = c.to_hsv();
        if s > 0.0 {
            self.hue = h;
        }
        self.changed();
        true
    }

    /// The colour picker goes back to the brush's colour (and hue).
    pub fn end_effect_colour(&mut self) {
        if let Some((_, hue)) = self.colour_target.take() {
            self.hue = hue;
            self.changed();
        }
    }

    /// The colour of the well open (an effect's or a path layer's), at the current frame.
    pub(super) fn effect_colour(&self) -> Option<Rgba> {
        match self.colour_target?.0 {
            Well::Effect { row, id } => {
                let e = self.effect_list(row)?.iter().find(|e| e.id == id)?;
                colour_of(&e.at(self.effect_frame(row)))
            }
            Well::Path { id, stroke } => self.path_colour(id, stroke),
            Well::Text { id, stroke } => self.text_colour(id, stroke),
            Well::Guide { slot } => self.guide_colour(slot),
            Well::Marker { index } => self.marker_colour(index),
            Well::Paper => self.paper_colour(),
        }
    }

    /// Sets the colour of the well open (its alpha as it was).
    pub(super) fn set_target_colour(&mut self, c: Rgba) {
        let Some((well, _)) = self.colour_target else { return };
        match well {
            Well::Effect { row, id } => {
                let alpha = self.effect_colour().map_or(1.0, |was| was.a);
                self.set_effect_colour(row, id, EffectControl::Colour, c.with_alpha(alpha));
            }
            Well::Path { id, stroke } => {
                self.set_path_colour(id, stroke, c, false);
            }
            Well::Text { id, stroke } => {
                self.set_text_colour(id, stroke, c, false);
            }
            Well::Guide { slot } => {
                // the ruler's alpha stays as it was (the picker sets the colour)
                let alpha = self.guide_colour(slot).map_or(1.0, |was| was.a);
                self.set_guide_colour(slot, c.with_alpha(alpha));
            }
            Well::Marker { index } => {
                // a marker's colour has no alpha
                let rgb = c.clamped().with_alpha(1.0).rgb_hex();
                self.edit_marker(index, super::markers::MarkerEdit::Colour { colour: Some(rgb) });
            }
            Well::Paper => {
                self.set_paper_colour(c);
            }
        }
    }

    // ---- the right bar's trash ----

    /// What the right bar's trash deletes: the selected effect while the Properties panel shows
    /// its layer (`properties`: its tab, the row's or the drawing layer's), else the drawing.
    pub(super) fn trash_effect(&self, properties: Option<bool>) -> Option<(bool, Id)> {
        let row = properties?;
        let id = self.effect_pick?;
        self.effect_list(row)?.iter().any(|e| e.id == id).then_some((row, id))
    }

    /// Whether the trash shows: an effect to delete, or a drawing with something in it (with
    /// Settings' Quick Layer Delete Button on Delete Animation Layer, a row to delete). A drawing
    /// holding only one empty layer is a drawing with nothing in it: its last layer trashed, the
    /// trash hides.
    pub fn trash_shown(&self, properties: Option<bool>) -> bool {
        if self.quick_delete_rows {
            return self.clip().is_some_and(|c| self.layer < c.layers.len() && c.layers.len() > 1);
        }
        self.trash_effect(properties).is_some() || self.current_drawing().is_some_and(|d| !bare_drawing(d))
    }

    /// The trash tapped, as Settings' Quick Layer Delete Button says. Delete Animation Layer: the
    /// selected row and the rows selected beside it. Delete Drawing Layer: the selected effect,
    /// else (with a selection) the selected layer's pixels inside it, else the selected layer and
    /// the layers selected beside it, never a piece of sound; a drawing's last layer leaves the
    /// drawing where it is, empty.
    pub fn trash(&mut self, properties: Option<bool>) -> bool {
        if self.quick_delete_rows {
            let row = self.layer;
            return self.delete_chosen(super::LayerList::Rows, row);
        }
        match self.trash_effect(properties) {
            Some((row, id)) => self.delete_effect(row, id),
            None if self.has_selection() => self.clear_selected_pixels(),
            None => self.delete_chosen_layers(),
        }
    }

    /// The delete key: the trash's, with the selected effect found in whichever list holds it (the
    /// Properties panel open or not).
    pub fn quick_delete(&mut self) -> bool {
        let row = self.trash_effect(Some(true)).is_some();
        self.trash(Some(row))
    }

    /// The selected layer of the current drawing and those selected beside it; when they are all
    /// its layers, the drawing stays on its frames, empty (a drawing always holds a layer here: a
    /// fresh empty one takes their place).
    fn delete_chosen_layers(&mut self) -> bool {
        let i = self.selected_drawing_layer();
        let Some(layer) = self.current_drawing().and_then(|d| d.layers.get(i)) else { return false };
        if layer.is_audio() {
            return false;
        }
        self.delete_chosen(super::LayerList::DrawingLayers, i) || self.empty_current_drawing()
    }

    /// The Layers panel's Delete on layer `index` of the current drawing: by its menu (`chosen`)
    /// with the layers selected beside it, by its swipe alone. When that is all of the drawing's
    /// layers, the drawing stays on its frames, empty, as the trash leaves it (it once did nothing).
    pub fn delete_panel_layer(&mut self, index: usize, chosen: bool) -> bool {
        if self.current_drawing().is_none_or(|d| index >= d.layers.len()) {
            return false;
        }
        let deleted = if chosen {
            self.delete_chosen(super::LayerList::DrawingLayers, index)
        } else {
            self.delete_drawing_layer(index)
        };
        deleted || self.empty_current_drawing()
    }

    /// Every layer of the current drawing deleted, a fresh empty layer in their place (nothing done
    /// when it holds only such a layer already). One undo step.
    fn empty_current_drawing(&mut self) -> bool {
        self.step(Step::DrawingCleared, |e| {
            match e.current_drawing() {
                None => return false,
                Some(d) if bare_drawing(d) => return false,
                Some(_) => {}
            }
            let layer = e.project.new_drawing_layer("Layer 1");
            let Some(d) = e.current_drawing_mut() else { return false };
            d.layers = vec![layer];
            e.drawing_layer = 0;
            e.clear_secondary_in_step();
            true
        })
    }
}

/// Whether drawing `d` has nothing in it: one layer, empty (no pixels, vector, path, text, symbol,
/// sound, group or effects). Ours keeps such a layer where a drawing's last layer was deleted.
fn bare_drawing(d: &tooncraft_engine::project::Drawing) -> bool {
    let [l] = d.layers.as_slice() else { return false };
    l.pixels.is_clear()
        && l.vector.is_none()
        && l.path.is_none()
        && l.text.is_none()
        && l.symbol.is_none()
        && l.audio.is_none()
        && l.group.is_none()
        && l.effects.is_empty()
}

/// The colour an effect's well shows (a shadow's opacity as its alpha), if it has one.
fn colour_of(k: &EffectKind) -> Option<Rgba> {
    match k {
        EffectKind::DropShadow { colour, opacity, .. } => Some(colour.with_alpha(*opacity)),
        EffectKind::ChromaKey { colour, .. } | EffectKind::Stroke { colour, .. } => Some(*colour),
        _ => None,
    }
}

/// Keys control `control` of `e` at `local` with its value in `now` where its channel has keys;
/// else changes the plain settings by `set`. True (a change was made).
fn keyed_or_plain(
    e: &mut Effect,
    now: &EffectKind,
    control: EffectControl,
    local: i64,
    set: impl FnOnce(&mut EffectKind),
) -> bool {
    let keyed =
        channel(&e.kind, control).filter(|(id, _)| e.keyframes.channel(id).is_some()).zip(key_value(now, control));
    match keyed {
        Some(((id, kind), value)) => {
            if let Some(ch) = e.keyframes.channel_mut(id, kind) {
                ch.set(local, value, &tooncraft_engine::easing::Easing::default());
            }
        }
        None => set(&mut e.kind),
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Viewport;
    use tooncraft_engine::geom::Vec2;
    use tooncraft_engine::project::Project;

    fn editor() -> Editor {
        let mut e = Editor::new(Project::new("t", 100, 80, 24));
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        e
    }

    #[test]
    fn effects_are_added_selected_hidden_moved_and_deleted_each_one_step() {
        let mut e = editor();
        assert!(e.effects(false).is_empty());
        assert!(e.add_effect(false, effects::GAUSSIAN_BLUR));
        assert!(e.add_effect(false, effects::STROKE));
        let list = e.effects(false);
        assert_eq!(list.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), vec!["Gaussian Blur", "Stroke"]);
        assert!(list[1].selected && !list[0].selected);
        assert_eq!(e.effect_card(false).unwrap().title, "Stroke");
        // the row's own list is apart
        assert!(e.effects(true).is_empty());
        assert!(e.set_effect_visible(false, list[0].id, false));
        assert!(!e.effects(false)[0].visible);
        assert!(e.move_effect(false, 1, 0));
        assert_eq!(e.effects(false)[0].name, "Stroke");
        assert!(e.delete_effect(false, list[1].id));
        assert_eq!(e.effects(false).len(), 1);
        assert!(e.effect_card(false).is_none());
        // undo walks back each step
        e.undo();
        assert_eq!(e.effects(false).len(), 2);
        e.undo();
        assert_eq!(e.effects(false)[0].name, "Gaussian Blur");
        e.undo();
        e.undo();
        e.undo();
        assert!(e.effects(false).is_empty());
    }

    /// An effect added or picked over a drawing tool puts the tool down, so the layer shows what
    /// the effect makes of it at once: no tool chosen, a press draws nothing; any tool taps back
    /// in as a fresh pick. A tool that shows effects (the pipette) stays in hand.
    #[test]
    fn an_effect_added_or_picked_puts_a_drawing_tool_down_so_it_shows() {
        let mut e = editor();
        assert_eq!(e.tool(), crate::editor::Tool::Brush);
        assert!(!e.tool_resting() && !e.effects_shown());
        assert!(e.add_effect(false, effects::GAUSSIAN_BLUR));
        assert!(e.tool_resting() && e.effects_shown());
        assert!(!e.stroke_begin(Vec2::new(150.0, 100.0), 1.0));
        // the brush tapped again: in hand (not its second tap), the effect hidden again
        assert!(!e.tap_tool(crate::editor::Tool::Brush));
        assert!(!e.tool_resting() && !e.effects_shown());
        assert!(e.stroke_begin(Vec2::new(150.0, 100.0), 1.0));
        e.stroke_end();
        // picking the effect (none picked first) puts it down again; picking none leaves it be
        let id = e.effects(false)[0].id;
        e.select_effect(None);
        assert!(!e.tool_resting());
        e.select_effect(Some(id));
        assert!(e.tool_resting());
        e.tap_tool(crate::editor::Tool::Eraser);
        assert!(!e.tool_resting() && e.tool() == crate::editor::Tool::Eraser);
        // a tool that shows effects stays in hand
        e.tap_tool(crate::editor::Tool::Pipette);
        assert!(e.add_effect(false, effects::STROKE));
        assert!(!e.tool_resting() && e.tool() == crate::editor::Tool::Pipette);
    }

    /// A blur added while the bone tool turns a pixel layer's bones (a tester's steps: Mesh, then
    /// Bones, then Gaussian Blur): the bone tool gives way to the transform tool, which on a pixel
    /// layer works on its pixels and so shows the layer without its effects; it is put down, so the
    /// blur shows at once. An effect picked with the FX switch off turns it on.
    #[test]
    fn an_effect_added_from_the_bone_tool_shows_though_the_transform_tool_takes_over() {
        use crate::editor::Tool;
        let mut e = editor();
        e.set_pixel_edit_switching(true);
        e.tap_tool(Tool::Pointer);
        // the transform tool works on the pixel layer's pixels: effects hidden
        assert!(!e.tool_shows_effects());
        assert!(e.add_effect(false, effects::MESH));
        assert!(e.add_effect(false, effects::BONES));
        e.pick_bone_mode(crate::editor::BoneMode::Transform);
        assert!(e.tool() == Tool::Bone && e.effects_shown());
        assert!(e.add_effect(false, effects::GAUSSIAN_BLUR));
        assert_eq!(e.tool(), Tool::Pointer);
        assert!(e.tool_resting() && e.effects_shown());
        // (no tool in hand: no box)
        assert!(e.transform_gizmo().is_none());
        // the transform tool taken up again hides them (it works on the pixels) ...
        e.tap_tool(Tool::Pointer);
        assert!(!e.tool_resting() && !e.effects_shown());
        // ... and the blur picked again, with the FX switch off, shows it: effects on, the tool down
        e.set_effects_enabled(false);
        let blur = e.effects(false)[2].id;
        e.select_effect(None);
        e.select_effect(Some(blur));
        assert!(e.effects_enabled() && e.tool_resting() && e.effects_shown());
        // an effect added with the FX switch off turns it on too
        e.set_effects_enabled(false);
        e.tap_tool(Tool::Pipette);
        assert!(e.add_effect(false, effects::PIXELATE));
        assert!(e.effects_enabled() && e.effects_shown() && e.tool() == Tool::Pipette);
    }

    /// A Turbulent Displace lists among the filters after Halftone; its card is three, the first
    /// titled with its name (Intensity, Size, Offset X/Y, Complexity, Seed), then its evolution and
    /// its anti-aliasing; each control changes what it names, within its range.
    #[test]
    fn a_turbulent_displace_has_three_cards_and_each_control_sets_its_setting() {
        use EffectControl as C;
        let mut e = editor();
        let filters = &e.effect_groups(false)[0];
        let names: Vec<&str> = filters.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names.last(), Some(&"Turbulent Displace"));
        assert_eq!(names[names.len() - 2], "Halftone");
        assert!(e.add_effect(false, effects::TURBULENT_DISPLACE));
        let cards = e.effect_cards(false);
        let titles: Vec<&str> = cards.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["Turbulent Displace", "", ""]);
        let labels = |c: &EffectCard| c.rows.iter().map(|r| r.label.clone()).collect::<Vec<_>>();
        assert_eq!(labels(&cards[0]), ["Intensity", "Size", "Offset X", "Offset Y", "Complexity", "Seed"]);
        assert_eq!(
            labels(&cards[1]),
            ["Evolution", "Evolution Cycle Length", "Frames per Evolution", "Animation Mode"]
        );
        assert_eq!(labels(&cards[2]), ["Anti-Aliasing"]);
        let text = |r: &EffectRow| match &r.kind {
            EffectRowKind::Slider { text, bipolar, .. } => {
                assert!(!bipolar);
                text.clone()
            }
            EffectRowKind::Choice { options, chosen } => options.get(*chosen as usize).cloned().unwrap_or_default(),
            EffectRowKind::Toggle { on } => format!("{on}"),
            _ => String::new(),
        };
        let shown: Vec<String> = cards.iter().flat_map(|c| &c.rows).map(text).collect();
        assert_eq!(shown, ["2%", "80", "0px", "0px", "1", "1", "0.00", "3", "3", "Discrete", "true"]);
        let id = cards[0].id;
        assert!(e.set_effect_number(false, id, C::Intensity, 5.0));
        assert!(e.set_effect_number(false, id, C::Size, 509.4));
        assert!(e.set_effect_number(false, id, C::OffsetX, -600.0));
        assert!(e.set_effect_number(false, id, C::Seed, 188_034.4));
        assert!(e.set_effect_number(false, id, C::Evolution, 5.0854));
        assert!(e.set_effect_number(false, id, C::FramesPerEvolution, 13.0));
        assert!(e.choose_effect_option(false, id, C::AnimationMode, 2));
        assert!(e.set_effect_flag(false, id, C::AntiAliasing, false));
        let shown: Vec<String> = e.effect_cards(false).iter().flat_map(|c| &c.rows).map(text).collect();
        assert_eq!(shown, ["200%", "509", "-512px", "0px", "1", "188034", "5.09", "3", "13", "Continuous", "false"]);
        // each a step of its own
        e.undo();
        let shown: Vec<String> = e.effect_cards(false).iter().flat_map(|c| &c.rows).map(text).collect();
        assert_eq!(shown[10], "true");
    }

    #[test]
    fn rows_list_only_the_effects_they_take() {
        let e = editor();
        let groups = e.effect_groups(true);
        assert_eq!(
            groups.iter().map(|g| g.title.as_str()).collect::<Vec<_>>(),
            vec!["Filters", "Rigging", "Layer Styles", "Property Modifiers"]
        );
        let available = |g: &[EffectGroup], name: &str| {
            g.iter().flat_map(|g| &g.items).find(|i| i.name == name).map(|i| i.available)
        };
        // the modifiers that move a layer aren't listed for a row: Parallax alone is
        assert_eq!(available(&groups, "Spin"), None);
        assert_eq!(available(&groups, "Noise"), None);
        assert_eq!(available(&groups, "Orient Along Motion Path"), None);
        assert_eq!(groups[3].items.len(), 1);
        assert_eq!(available(&groups, "Parallax"), Some(true));
        assert_eq!(available(&groups, "Mesh"), Some(true));
        assert_eq!(available(&groups, "Warp"), Some(true));
        assert_eq!(available(&groups, "Perspective"), Some(true));
        let layer = e.effect_groups(false);
        assert_eq!(available(&layer, "Spin"), Some(true));
        assert_eq!(available(&layer, "Orient Along Motion Path"), Some(true));
        assert_eq!(layer.iter().map(|g| g.items.len()).sum::<usize>(), 17);
        assert_eq!(available(&layer, "Gaussian Blur"), Some(true));
        let mut e = e;
        assert!(!e.add_effect(true, effects::SPIN));
        assert!(e.add_effect(true, effects::DROP_SHADOW));
    }

    #[test]
    fn settings_change_by_their_controls_and_key_where_they_have_keys() {
        let mut e = editor();
        e.add_effect(false, effects::DROP_SHADOW);
        let id = e.effects(false)[0].id;
        let card = e.effect_card(false).unwrap();
        let labels: Vec<&str> = card.rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, vec!["Blur Radius", "Color", "Offset X", "Offset Y", "In Global Space"]);
        assert!(matches!(&card.rows[0].kind, EffectRowKind::Slider { text, .. } if text == "20px"));
        assert!(matches!(card.rows[1].kind, EffectRowKind::Colour { a, alpha: true, .. } if (a - 0.6).abs() < 1e-6));
        assert!(matches!(card.rows[2].kind, EffectRowKind::Slider { bipolar: true, .. }));
        assert_eq!(card.rows[4].height, 47.0);
        // a slider's moves are one step, kept in range
        assert!(e.set_effect_number(false, id, EffectControl::Radius, 30.0));
        assert!(e.set_effect_number(false, id, EffectControl::Radius, 400.0));
        // a number typed into the radius's field: pixels, kept in range like a slider's move
        let EffectRowKind::Slider { min, max, unit, .. } = e.effect_card(false).unwrap().rows[0].kind.clone() else {
            panic!("the radius is a slider")
        };
        assert_eq!(unit, crate::chrome::slider::ValueUnit::Pixels);
        let t = crate::chrome::slider::slider_typed(unit, min, max, " 37 px".into()).unwrap();
        assert!((min + t * (max - min) - 37.0).abs() < 1e-3);
        let EffectRowKind::Slider { unit, .. } = e.effect_card(false).unwrap().rows[2].kind.clone() else {
            panic!("the offset is a slider")
        };
        assert_eq!(unit, crate::chrome::slider::ValueUnit::Pixels);
        assert!(
            matches!(&e.effect_card(false).unwrap().rows[0].kind, EffectRowKind::Slider { value, .. } if *value == 256.0)
        );
        e.undo();
        assert!(
            matches!(&e.effect_card(false).unwrap().rows[0].kind, EffectRowKind::Slider { value, .. } if *value == 20.0)
        );
        // the colour well carries the opacity
        assert!(e.set_effect_colour(false, id, EffectControl::Colour, Rgba::new(1.0, 0.0, 0.0, 0.25)));
        assert!(
            matches!(e.effect_card(false).unwrap().rows[1].kind, EffectRowKind::Colour { r, a, .. } if r == 1.0 && a == 0.25)
        );
        assert!(e.set_effect_flag(false, id, EffectControl::GlobalSpace, false));
        assert!(!e.set_effect_flag(false, id, EffectControl::ClipToBounds, true));
        // a keyed radius keys at the frame shown
        let list = e.effect_list_mut(false).unwrap();
        let ch = list[0].keyframes.channel_mut("ra", FLOAT).unwrap();
        ch.set(0, KeyValue::Float(10.0), &tooncraft_engine::easing::Easing::default());
        assert!(e.set_effect_number(false, id, EffectControl::Radius, 50.0));
        let list = e.effect_list(false).unwrap();
        assert_eq!(list[0].keyframes.channel("ra").unwrap().keys.len(), 1);
        assert_eq!(
            list[0].at(0),
            EffectKind::DropShadow {
                radius: 50.0,
                colour: Rgba::new(1.0, 0.0, 0.0, 1.0),
                opacity: 0.25,
                offset: Vec2::new(20.0, 20.0),
                global: false,
            }
        );
        // the plain radius stays as it was
        assert!(matches!(list[0].kind, EffectKind::DropShadow { radius, .. } if radius == 20.0));
    }

    #[test]
    fn a_colour_well_takes_the_pickers_colour_and_gives_the_brush_its_own_back() {
        let mut e = editor();
        e.set_colour(Rgba::from_rgb_hex(0x336699));
        e.add_effect(false, effects::DROP_SHADOW);
        let id = e.effects(false)[0].id;
        assert!(e.edit_effect_colour(false, id));
        // the picker shows the shadow's colour, and a change goes to it with its opacity kept
        assert_eq!(e.colour().rgb_hex(), 0x000000);
        e.set_colour_hsv(0.0, 1.0, 1.0);
        let card = e.effect_card(false).unwrap();
        assert!(matches!(card.rows[1].kind, EffectRowKind::Colour { r, a, .. } if r == 1.0 && (a - 0.6).abs() < 1e-6));
        e.end_effect_colour();
        assert_eq!(e.colour().rgb_hex(), 0x336699);
        // an effect without a colour has no well
        e.add_effect(false, effects::GAUSSIAN_BLUR);
        let blur = e.effects(false)[1].id;
        assert!(!e.edit_effect_colour(false, blur));
    }

    #[test]
    fn the_trash_deletes_the_selected_effect_where_the_panel_shows_it_else_the_layer() {
        let mut e = editor();
        e.add_effect(true, effects::GAUSSIAN_BLUR);
        assert!(e.trash_shown(Some(true)));
        // the panel shut or on the other tab: the layer goes
        assert_eq!(e.trash_effect(None), None);
        assert_eq!(e.trash_effect(Some(false)), None);
        assert!(e.trash(Some(true)));
        assert!(e.effects(true).is_empty());
        let drawing = e.current_drawing().map(|d| (d.id, d.layers[0].id));
        assert!(drawing.is_some());
        // the drawing's last layer: the drawing stays where it is, empty (a fresh layer in it)
        e.add_effect(false, effects::GAUSSIAN_BLUR);
        assert!(e.trash(None));
        let now = e.current_drawing().map(|d| (d.id, d.layers.len(), d.layers[0].id, d.layers[0].effects.len()));
        assert!(now.is_some_and(|(id, n, layer, fx)| Some(id) == drawing.map(|d| d.0)
            && n == 1
            && Some(layer) != drawing.map(|d| d.1)
            && fx == 0));
        // nothing more to take: no further step
        assert!(!e.trash(None));
        e.undo();
        assert_eq!(e.current_drawing().map(|d| d.layers[0].effects.len()), Some(1));
    }

    #[test]
    fn the_layers_panels_delete_on_a_drawings_last_layer_leaves_the_drawing_empty_as_the_trash_does() {
        use crate::editor::LayerList;
        let mut e = editor();
        // the drawing's only layer, drawn on (it once did nothing, by its menu or its swipe)
        let drawn = |e: &mut Editor| {
            if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(0)) {
                l.pixels.paste(1, 1, 1, 1, &[0, 0, 0, 255]);
            }
        };
        drawn(&mut e);
        let before = e.current_drawing().map(|d| (d.id, d.layers.len(), d.layers[0].id));
        assert_eq!(before.map(|b| b.1), Some(1));
        let emptied = |e: &Editor| {
            e.current_drawing().is_some_and(|d| {
                Some(d.id) == before.map(|b| b.0)
                    && d.layers.len() == 1
                    && d.layers[0].pixels.is_clear()
                    && Some(d.layers[0].id) != before.map(|b| b.2)
            })
        };
        for chosen in [true, false] {
            assert!(e.delete_panel_layer(0, chosen), "chosen {chosen}");
            assert!(emptied(&e), "chosen {chosen}: the drawing kept, a fresh empty layer in it");
            // one undo step back to the drawn layer
            assert!(e.undo());
            assert!(e.current_drawing().is_some_and(|d| d.layers.len() == 1 && !d.layers[0].pixels.is_clear()));
        }
        // with a second layer selected beside it, the menu's Delete takes both: the drawing empty
        assert!(e.add_drawing_layer());
        let at = e.current_drawing().and_then(|d| d.layers.iter().position(|l| !l.pixels.is_clear())).unwrap_or(0);
        e.select_drawing_layer(at);
        let other = e.current_drawing().and_then(|d| d.layers.iter().find(|l| l.pixels.is_clear()).map(|l| l.id));
        e.swipe_entry(LayerList::DrawingLayers, other.unwrap_or_default());
        assert_eq!(e.secondary_layers.len(), 1, "the empty one selected beside the drawn one");
        assert!(e.delete_panel_layer(at, true));
        assert!(e.current_drawing().is_some_and(|d| d.layers.len() == 1 && d.layers[0].pixels.is_clear()));
        assert!(e.undo());
        assert_eq!(e.current_drawing().map(|d| d.layers.len()), Some(2));
        // of two layers, one goes as before (the drawn one stays)
        let top = e.current_drawing().and_then(|d| d.layers.iter().position(|l| l.pixels.is_clear())).unwrap_or(0);
        assert!(e.delete_panel_layer(top, false));
        assert!(e.current_drawing().is_some_and(|d| d.layers.len() == 1 && !d.layers[0].pixels.is_clear()));
        // a bare drawing: nothing more to take; a place past its layers: nothing
        assert!(e.delete_panel_layer(0, true));
        assert!(!e.delete_panel_layer(0, true));
        assert!(!e.delete_panel_layer(0, false));
        assert!(!e.delete_panel_layer(5, true));
    }

    #[test]
    fn the_trash_deletes_the_selected_layers_or_rows_as_settings_say() {
        use crate::editor::LayerList;
        let mut e = editor();
        // a drawing of three layers, the top one selected: the trash takes it alone
        assert!(e.add_drawing_layer() && e.add_drawing_layer());
        let names =
            |e: &Editor| e.current_drawing().map(|d| d.layers.iter().map(|l| l.name.clone()).collect::<Vec<_>>());
        let before = names(&e).unwrap_or_default();
        assert_eq!(before.len(), 3);
        let top = e.selected_drawing_layer();
        assert!(e.trash_shown(None));
        assert!(e.trash(None));
        let after = names(&e).unwrap_or_default();
        assert_eq!(after.len(), 2);
        assert!(!after.contains(&before[top]));
        e.undo();
        assert_eq!(names(&e).unwrap_or_default(), before);
        // with another layer selected beside it, both go in one step; the last layer leaves the
        // drawing empty
        let chosen = e.selected_drawing_layer();
        let other = e
            .current_drawing()
            .and_then(|d| d.layers.iter().enumerate().find(|(i, _)| *i != chosen))
            .map(|(_, l)| l.id)
            .unwrap_or_default();
        e.swipe_entry(LayerList::DrawingLayers, other);
        assert!(e.trash(None));
        assert_eq!(names(&e).unwrap_or_default().len(), 1);
        // the last one, drawn on: a fresh empty layer in its place, the drawing kept
        if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(0)) {
            l.pixels.paste(1, 1, 1, 1, &[0, 0, 0, 255]);
        }
        assert!(e.trash(None));
        assert!(e.current_drawing().is_some_and(|d| d.layers.len() == 1 && d.layers[0].pixels.is_clear()));
        e.undo();
        assert!(e.current_drawing().is_some_and(|d| d.layers.len() == 1 && !d.layers[0].pixels.is_clear()));
        // Delete Animation Layer: the selected row and those beside it, never the last one
        e.set_quick_delete_rows(true);
        assert!(!e.trash_shown(None));
        assert!(!e.trash(None));
        assert!(e.add_layer() && e.add_layer());
        let rows = |e: &Editor| e.clip().map_or(0, |c| c.layers.len());
        assert_eq!(rows(&e), 3);
        assert!(e.trash_shown(None));
        let beside = e
            .clip()
            .and_then(|c| c.layers.iter().enumerate().find(|(i, _)| *i != e.layer))
            .map(|(_, r)| r.id)
            .unwrap_or_default();
        e.swipe_entry(LayerList::Rows, beside);
        assert!(e.trash(None));
        assert_eq!(rows(&e), 1);
        // the delete key does what the trash does
        assert!(e.add_layer());
        assert!(crate::keys::run(&mut e, crate::keys::Shortcut::Delete, 0.0));
        assert_eq!(rows(&e), 1);
    }

    /// A drawing whose last layer was trashed stays on its frames with nothing in it, and the trash
    /// hides (it showed there and did nothing): ours keeps one empty layer in such a drawing.
    #[test]
    fn the_trash_hides_on_a_drawing_holding_only_an_empty_layer() {
        let mut e = editor();
        let drawing = e.current_drawing().map(|d| (d.id, d.layers.len(), d.layers[0].pixels.is_clear()));
        assert_eq!(drawing.map(|d| (d.1, d.2)), Some((1, true)), "the fixture: one empty layer");
        for properties in [None, Some(false), Some(true)] {
            assert!(!e.trash_shown(properties), "{properties:?}: nothing to take");
        }
        assert!(!e.trash(None));
        // a dot drawn: shown; trashed: the drawing stays, hidden; undo: shown again
        if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(0)) {
            l.pixels.paste(1, 1, 1, 1, &[0, 0, 0, 255]);
        }
        assert!(e.trash_shown(None) && e.trash_shown(Some(false)));
        assert!(e.trash(None));
        assert_eq!(e.current_drawing().map(|d| d.id), drawing.map(|d| d.0), "the drawing kept");
        assert!(!e.trash_shown(None) && !e.trash_shown(Some(false)));
        assert!(e.undo());
        assert!(e.trash_shown(None));
        assert!(e.trash(None));
        // two empty layers: shown; one trashed: hidden
        assert!(e.add_drawing_layer());
        assert_eq!(e.current_drawing().map(|d| d.layers.len()), Some(2));
        assert!(e.trash_shown(None));
        assert!(e.trash(None));
        assert_eq!(e.current_drawing().map(|d| d.layers.len()), Some(1));
        assert!(!e.trash_shown(None));
        // an effect on the drawing layer: shown, by the panel or not; the effect trashed: hidden
        assert!(e.add_effect(false, effects::GAUSSIAN_BLUR));
        assert!(e.trash_shown(None) && e.trash_shown(Some(false)));
        assert!(e.trash(Some(false)));
        assert!(e.effects(false).is_empty());
        assert!(!e.trash_shown(None) && !e.trash_shown(Some(false)));
        // a row's effect: shown where the panel shows the row's, not otherwise
        assert!(e.add_effect(true, effects::GAUSSIAN_BLUR));
        assert!(e.trash_shown(Some(true)));
        assert!(!e.trash_shown(None) && !e.trash_shown(Some(false)));
        assert!(e.trash(Some(true)));
        assert!(!e.trash_shown(Some(true)));
        assert_eq!(e.current_drawing().map(|d| d.id), drawing.map(|d| d.0), "the drawing still there");
        // Delete Animation Layer: a row to take, the drawing's layers aside
        e.set_quick_delete_rows(true);
        assert!(!e.trash_shown(None));
        assert!(e.add_layer());
        assert!(e.trash_shown(None));
    }

    #[test]
    fn the_delete_key_finds_the_selected_effect_with_the_panel_shut() {
        let mut e = editor();
        e.add_effect(true, effects::GAUSSIAN_BLUR);
        assert!(crate::keys::run(&mut e, crate::keys::Shortcut::Delete, 0.0));
        assert!(e.effects(true).is_empty());
        assert!(e.current_drawing().is_some());
        e.add_effect(false, effects::STROKE);
        assert!(crate::keys::run(&mut e, crate::keys::Shortcut::Delete, 0.0));
        assert!(e.effects(false).is_empty());
        assert!(e.current_drawing().is_some());
        // nothing selected left, its only layer empty: nothing more to take, the drawing stays
        assert!(!crate::keys::run(&mut e, crate::keys::Shortcut::Delete, 0.0));
        assert!(e.current_drawing().is_some());
    }

    #[test]
    fn a_group_of_rows_with_effects_shows_their_picture_on_the_canvas() {
        use tooncraft_engine::layered::Layered;
        // a group with a blur holding the row drawn on
        let mut p = Project::new("t", 100, 80, 24);
        let mut g = p.new_row_group("G");
        g.effects.push(Effect::new(p.new_id(), effects::GAUSSIAN_BLUR));
        let clip = &mut p.scenes[0];
        clip.layers[0].depth = 1;
        clip.layers[0].drawings[0].layers[0].pixels.paste(40, 30, 10, 10, &[255; 400]);
        let layer = clip.layers[0].drawings[0].layers[0].id;
        clip.layers.insert(0, g);
        clip.settle_groups();
        let group = clip.layers[0].id;
        let mut e = Editor::new(p);
        // the transform tool shows effects (the brush wouldn't)
        e.pick_tool(crate::editor::Tool::Pointer);
        let shown = |e: &mut Editor| -> Vec<u64> {
            e.render_frame().layers.iter().flat_map(Layered::leaves).map(|l| l.id).collect()
        };
        // the group's picture in place of what it holds
        assert_eq!(shown(&mut e), [group]);
        // effects not shown (the FX switch): what it holds, as it is
        e.set_effects_enabled(false);
        assert_eq!(shown(&mut e), [layer]);
    }

    /// The FX button is lit only while effects show (a tester's scene: a blurred group seen
    /// paused with the brush in hand, the button lit, the blur not shown). The brush, the fill and
    /// text show the layers as they are with the switch on: the button unlit, and a tap on it
    /// shows them at once, the tool put down, as an effect picked does; lit, a tap hides them.
    #[test]
    fn the_fx_button_is_lit_only_while_effects_show() {
        use crate::editor::Tool;
        use tooncraft_engine::layered::Layered;
        let mut p = Project::new("t", 100, 80, 24);
        let mut g = p.new_row_group("Flashbang");
        g.effects.push(Effect::new(p.new_id(), effects::GAUSSIAN_BLUR));
        let clip = &mut p.scenes[0];
        clip.layers[0].depth = 1;
        clip.layers[0].drawings[0].layers[0].pixels.paste(40, 30, 10, 10, &[255; 400]);
        let layer = clip.layers[0].drawings[0].layers[0].id;
        clip.layers.insert(0, g);
        clip.settle_groups();
        let group = clip.layers[0].id;
        let mut e = Editor::new(p);
        let shown = |e: &mut Editor| -> Vec<u64> {
            e.render_frame().layers.iter().flat_map(Layered::leaves).map(|l| l.id).collect()
        };
        let lit = |e: &Editor| e.timeline().effects_lit;
        // the transform tool shows them: lit
        e.tap_tool(Tool::Pointer);
        assert!(e.effects_shown() && lit(&e));
        assert_eq!(shown(&mut e), [group]);
        // the brush, the fill and text show the layers as they are: unlit, the switch still on
        for tool in [Tool::Brush, Tool::Fill, Tool::Text] {
            e.tap_tool(tool);
            assert!(e.effects_enabled() && !e.effects_shown() && !lit(&e), "{tool:?}");
            assert_eq!(shown(&mut e), [layer], "{tool:?}");
        }
        // a tap on the unlit button under the brush shows them at once: the brush put down
        e.tap_tool(Tool::Brush);
        e.tap_effects();
        assert!(e.tool_resting() && e.effects_shown() && lit(&e));
        assert_eq!(shown(&mut e), [group]);
        // lit, a tap hides them; again, they show
        e.tap_effects();
        assert!(!e.effects_enabled() && !e.effects_shown() && !lit(&e));
        e.tap_effects();
        assert!(e.effects_enabled() && e.effects_shown() && lit(&e));
        // the switch off under the brush: a tap shows them, the brush put down
        e.tap_tool(Tool::Brush);
        e.set_effects_enabled(false);
        e.tap_effects();
        assert!(e.effects_enabled() && e.tool_resting() && lit(&e));
        // the transform tool with the switch off: a tap turns it on, the tool kept in hand
        e.tap_tool(Tool::Pointer);
        e.set_effects_enabled(false);
        assert!(!lit(&e));
        e.tap_effects();
        assert!(e.effects_enabled() && !e.tool_resting() && e.tool() == Tool::Pointer && lit(&e));
    }

    #[test]
    fn values_are_written_as_the_cards_show_them() {
        assert_eq!(text(20.0, Format::Px(0)), "20px");
        assert_eq!(text(2.5, Format::Px(1)), "2.5px");
        assert_eq!(text(0.12, Format::Percent(0)), "12%");
        assert_eq!(text(std::f32::consts::FRAC_PI_4, Format::Angle), "45°");
        assert_eq!(text(1.0, Format::Turns), "1 turns per second");
        assert_eq!(decimals(-10.0, 2), "-10");
        assert_eq!(decimals(0.126, 2), "0.13");
    }

    #[test]
    fn a_picked_effect_leaves_the_panel_to_its_own_cards() {
        let mut e = editor();
        // added, an effect is picked: the panel shows the Effects card and its cards alone
        assert!(e.add_effect(false, effects::ORIENT));
        assert!(e.effect_picked(false));
        // Orient has no settings: nothing after the Effects card at all
        assert!(e.effect_cards(false).is_empty());
        // the row's tab has none picked of its own
        assert!(!e.effect_picked(true));
        // none picked: Blending and Transform come back
        e.select_effect(None);
        assert!(!e.effect_picked(false));
        let id = e.effects(false)[0].id;
        e.select_effect(Some(id));
        assert!(e.effect_picked(false));
    }

    #[test]
    fn a_row_with_no_drawing_on_the_frame_shows_an_empty_panel() {
        let mut e = editor();
        // frame 1 holds the new project's drawing: tabs and cards
        assert!(!e.properties_blank());
        assert_eq!(e.property_tabs().len(), 2);
        // frame 3 holds none: the header alone
        e.go_to_frame(3);
        assert!(e.properties_blank());
        // a drawing there: back again
        assert!(e.add_drawing());
        assert!(!e.properties_blank());
        // a group of rows and the camera are never blank
        assert!(e.add_camera());
        e.go_to_frame(9);
        assert!(e.camera_selected() && !e.properties_blank());
    }
}
