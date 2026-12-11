//! The brush editor: its eleven tabs, the cards of controls each shows for a brush (values
//! formatted as the interface shows them), what each control changes, the lists its pickers
//! offer, and the scratch pad beside it. Both interfaces draw the cards as given and send back
//! which control changed; Done keeps the edited brush, Cancel drops it.

use tooncraft_engine::brush::stroke::Colours;
use tooncraft_engine::brush::textures::{self, TextureKind as Kind};
use tooncraft_engine::brush::{
    BlendMode, BrushMode, BrushSettings, GrainMode, LineCap, LineJoin, Sample, Setting, StrokeBuilder, Switch,
};
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::paint::{PaintMode, StrokePaint};
use tooncraft_engine::raster::Raster;

use crate::icons::Icon;

/// The editor's tabs, top to bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum EditorTab {
    Stroke,
    Shape,
    Grain,
    Scatter,
    Size,
    Opacity,
    Rotation,
    DualBrush,
    WetMix,
    ColourDynamics,
    General,
}

impl EditorTab {
    pub const ALL: [EditorTab; 11] = [
        EditorTab::Stroke,
        EditorTab::Shape,
        EditorTab::Grain,
        EditorTab::Scatter,
        EditorTab::Size,
        EditorTab::Opacity,
        EditorTab::Rotation,
        EditorTab::DualBrush,
        EditorTab::WetMix,
        EditorTab::ColourDynamics,
        EditorTab::General,
    ];
}

/// A tab's label (two words go on two lines).
#[uniffi::export]
pub fn editor_tab_label(tab: EditorTab) -> String {
    match tab {
        EditorTab::Stroke => "Stroke",
        EditorTab::Shape => "Shape",
        EditorTab::Grain => "Grain",
        EditorTab::Scatter => "Scatter",
        EditorTab::Size => "Size",
        EditorTab::Opacity => "Opacity",
        EditorTab::Rotation => "Rotation",
        EditorTab::DualBrush => "Dual Brush",
        EditorTab::WetMix => "Wet Mix",
        EditorTab::ColourDynamics => "Color Dynamics",
        EditorTab::General => "General",
    }
    .to_owned()
}

#[uniffi::export]
pub fn editor_tab_icon(tab: EditorTab) -> Icon {
    match tab {
        EditorTab::Stroke => Icon::TabStroke,
        EditorTab::Shape => Icon::TabShape,
        EditorTab::Grain => Icon::TabGrain,
        EditorTab::Scatter => Icon::TabScatter,
        EditorTab::Size => Icon::TabSize,
        EditorTab::Opacity => Icon::TabOpacity,
        EditorTab::Rotation => Icon::TabRotation,
        EditorTab::DualBrush => Icon::TabDualBrush,
        EditorTab::WetMix => Icon::TabWetMix,
        EditorTab::ColourDynamics => Icon::TabColour,
        EditorTab::General => Icon::TabGeneral,
    }
}

/// A shape or a grain picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum TextureKind {
    Shape,
    Grain,
}

impl TextureKind {
    pub fn engine(self) -> Kind {
        match self {
            TextureKind::Shape => Kind::Shape,
            TextureKind::Grain => Kind::Grain,
        }
    }
}

/// What a row of the editor changes. `Number` and `Switch` index `Setting::ALL` and
/// `Switch::ALL`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum Control {
    Number { index: u32 },
    Switch { index: u32 },
    BrushMode,
    BlendMode,
    GrainBlendMode,
    DualBlendMode,
    LineCap,
    LineJoin,
    GrainMode,
    DualSelect,
    DualEnabled,
    Texture { kind: TextureKind },
    Name,
    Reset,
    Share,
}

fn number(s: Setting) -> Control {
    Control::Number { index: Setting::ALL.iter().position(|x| *x == s).unwrap_or(0) as u32 }
}

fn switch(s: Switch) -> Control {
    Control::Switch { index: Switch::ALL.iter().position(|x| *x == s).unwrap_or(0) as u32 }
}

/// How a row looks.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum RowKind {
    /// A slider: the thumb's place along the track (0..1) and the value as shown.
    Slider {
        position: f32,
        text: String,
    },
    Toggle {
        on: bool,
    },
    /// A row that opens a list, showing the chosen item.
    Choice {
        value: String,
    },
    Segments {
        labels: Vec<String>,
        chosen: u32,
    },
    /// The picture's preview; a tap opens the textures sheet.
    Texture {
        id: String,
    },
    /// The brush's name.
    Text {
        value: String,
    },
    Button,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EditorRow {
    pub control: Control,
    pub label: String,
    pub kind: RowKind,
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EditorCard {
    pub title: Option<String>,
    pub rows: Vec<EditorRow>,
    /// The card's height, its padding and title included.
    pub height: f32,
}

/// A picker's group of items under its heading (none: the items alone), each item with its icon
/// before its name when `icons` has one for each (empty: names alone).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChoiceGroup {
    pub title: Option<String>,
    pub items: Vec<String>,
    pub icons: Vec<Icon>,
}

/// The editor's sizes (interface units).
pub const SLIDER_ROW: f32 = 63.0;
pub const ROW: f32 = 47.0;
pub const BUTTON_ROW: f32 = 50.0;
pub const TEXTURE_ROW: f32 = 324.0;
pub const CARD_TITLE: f32 = 30.0;
/// What the Wet Mix tab says while the dual brush is on (a dual brush paints dry).
pub const WET_MIX_OFF_FOR_DUAL: &str = "Turn the dual brush off to set the wet mix";
/// Above the first row and below the last, inside a card.
pub const CARD_PAD: f32 = 3.5;
pub const CARD_GAP: f32 = 13.0;

/// How a number shows.
fn value_text(s: Setting, v: f32) -> String {
    match s {
        Setting::MinSize | Setting::MaxSize => format!("{}px", v.round() as i64),
        Setting::BaseRotation | Setting::TiltThreshold => format!("{}°", v.to_degrees().round() as i64),
        Setting::StampCount => format!("{}", v.round() as i64),
        _ => format!("{}%", (v * 100.0).round() as i64),
    }
}

/// The value of a number typed into setting `s`'s slider, in the units its value shows in
/// ([`value_text`]: pixels for the sizes, degrees for the angles, a count for the stamps, else
/// percent), held within its range; none when the text holds no number.
pub fn typed_value(s: Setting, text: &str) -> Option<f32> {
    let v = crate::chrome::slider::typed_number(text)?;
    let v = match s {
        Setting::MinSize | Setting::MaxSize | Setting::StampCount => v,
        Setting::BaseRotation | Setting::TiltThreshold => v.to_radians(),
        _ => v / 100.0,
    };
    let (lo, hi) = s.range();
    Some(v.clamp(lo.min(hi), lo.max(hi)))
}

/// The slider's place for a value.
fn position_of(s: Setting, v: f32) -> f32 {
    let (lo, hi) = s.range();
    if hi - lo <= 0.0 { 0.0 } else { ((v - lo) / (hi - lo)).clamp(0.0, 1.0) }
}

/// The value at a slider's place: linear over the range, pulled onto 0 (for controls working
/// either way) or onto 100 % (for ranges past it) within 3 % of the range.
pub fn value_at(s: Setting, position: f32) -> f32 {
    let (lo, hi) = s.range();
    let p = if position.is_finite() { position.clamp(0.0, 1.0) } else { 0.0 };
    let v = lo + p * (hi - lo);
    let snap = (hi - lo) * 0.03;
    if lo < 0.0 && hi > 0.0 && v.abs() < snap {
        0.0
    } else if (0.0..1.0).contains(&lo) && hi > 1.0 && (v - 1.0).abs() < snap {
        1.0
    } else {
        v
    }
}

enum R {
    N(Setting, &'static str),
    S(Switch, &'static str),
    C(Control, &'static str),
    Seg(Control, [&'static str; 2]),
    Tex(TextureKind),
    Name,
    B(Control, &'static str),
    Toggle(Control, &'static str, bool),
}

fn blend_label(m: BlendMode) -> String {
    m.label().to_owned()
}

/// The cards of `tab` for `b` (the brush being edited: the second one when `secondary`), with
/// `primary` the first brush (whose relative size and dual switch they show).
pub fn cards(primary: &BrushSettings, b: &BrushSettings, tab: EditorTab, secondary: bool) -> Vec<EditorCard> {
    use R::*;
    let vector = b.mode != BrushMode::Pixel;
    let mut spec: Vec<(Option<&str>, Vec<R>)> = Vec::new();
    match tab {
        EditorTab::Stroke => {
            spec.push((None, vec![C(Control::BrushMode, "Brush Mode")]));
            spec.push((None, vec![N(Setting::Spacing, "Spacing"), N(Setting::FallOff, "Fall-Off")]));
            spec.push((
                Some("Smoothing"),
                vec![
                    N(Setting::Smoothing, "Intensity"),
                    S(Switch::ShowGap, "Show Gap"),
                    S(Switch::CatchUp, "Catch Up When Stroke Ends"),
                    S(Switch::AdjustWithSpeed, "Adjust With Speed"),
                ],
            ));
            if vector {
                spec.push((
                    None,
                    vec![
                        N(Setting::VectorSmoothing, "Vector Smoothing"),
                        C(Control::LineCap, "Line Cap"),
                        C(Control::LineJoin, "Line Join"),
                    ],
                ));
            }
            spec.push((None, vec![C(Control::BlendMode, "Blend Mode"), S(Switch::DrawBehind, "Draw Behind")]));
            spec.push((
                None,
                vec![
                    S(Switch::AntiAliasing, "Anti-Aliasing"),
                    S(Switch::PixelPerfect, "Pixel Perfect"),
                    S(Switch::GammaCorrect, "Gamma-Correct Blending"),
                    S(Switch::AutoFill, "Auto Fill"),
                ],
            ));
        }
        EditorTab::Shape => {
            spec.push((None, vec![Tex(TextureKind::Shape)]));
            spec.push((
                None,
                vec![
                    S(Switch::ShapeInverted, "Inverted"),
                    S(Switch::ShapeFlipX, "Flip X"),
                    S(Switch::ShapeFlipY, "Flip Y"),
                ],
            ));
        }
        EditorTab::Grain => {
            spec.push((None, vec![Tex(TextureKind::Grain)]));
            spec.push((
                None,
                vec![
                    Seg(Control::GrainMode, ["Per Stamp", "Per Stroke"]),
                    S(Switch::GrainInverted, "Inverted"),
                    N(Setting::GrainMovement, "Movement"),
                    N(Setting::GrainScale, "Scale"),
                ],
            ));
            spec.push((None, vec![C(Control::GrainBlendMode, "Blend Mode")]));
            spec.push((None, vec![N(Setting::GrainBrightness, "Brightness"), N(Setting::GrainContrast, "Contrast")]));
            spec.push((
                None,
                vec![
                    N(Setting::GrainDepth, "Depth"),
                    N(Setting::GrainDepthJitter, "Jitter"),
                    N(Setting::GrainDepthPressure, "Pressure Control"),
                    N(Setting::GrainDepthTilt, "Tilt Control"),
                    N(Setting::GrainDepthSpeed, "Speed Control"),
                ],
            ));
        }
        EditorTab::Scatter => {
            spec.push((
                None,
                vec![
                    N(Setting::Scatter, "Scatter"),
                    S(Switch::ScatterAllDirections, "All Directions"),
                    N(Setting::ScatterPressure, "Pressure Control"),
                ],
            ));
            spec.push((
                None,
                vec![
                    N(Setting::StampCount, "Stamp Count"),
                    N(Setting::StampCountJitter, "Stamp Count Jitter"),
                    N(Setting::StampCountPressure, "Stamp Count Pressure Control"),
                ],
            ));
        }
        EditorTab::Size => {
            if secondary {
                spec.push((None, vec![N(Setting::RelativeDualSize, "Relative Secondary Brush Size")]));
            }
            spec.push((None, vec![N(Setting::SizeJitter, "Jitter")]));
            spec.push((
                None,
                vec![
                    N(Setting::SizePressure, "Pressure Control"),
                    N(Setting::SizeTilt, "Tilt Control"),
                    N(Setting::SizeSpeed, "Speed Control"),
                    N(Setting::SizeRoll, "Barrel Roll Control"),
                ],
            ));
            spec.push((
                None,
                vec![
                    S(Switch::SizeCompression, "Tilt Control Size Compression"),
                    S(Switch::SizeTiltStretch, "Tilt Control Stretch"),
                    S(Switch::SizeTiltShift, "Tilt Control Shift"),
                ],
            ));
            spec.push((
                None,
                vec![
                    N(Setting::MinSize, "Min Size"),
                    N(Setting::MaxSize, "Max Size"),
                    N(Setting::DefaultSize, "Default Size"),
                ],
            ));
        }
        EditorTab::Opacity => {
            spec.push((Some("Flow"), vec![N(Setting::Flow, "Flow"), N(Setting::FlowJitter, "Jitter")]));
            spec.push((
                None,
                vec![
                    N(Setting::FlowPressure, "Pressure Control"),
                    N(Setting::FlowTilt, "Tilt Control"),
                    N(Setting::FlowSpeed, "Speed Control"),
                    N(Setting::FlowRoll, "Barrel Roll Control"),
                ],
            ));
            spec.push((Some("Opacity"), vec![N(Setting::OpacityPressure, "Pressure Control")]));
            spec.push((
                None,
                vec![N(Setting::GradationTilt, "Gradation Tilt Control"), N(Setting::BleedTilt, "Bleed Tilt Control")],
            ));
            spec.push((None, vec![N(Setting::MinOpacity, "Min Opacity"), N(Setting::MaxOpacity, "Max Opacity")]));
        }
        EditorTab::Rotation => {
            spec.push((
                None,
                vec![
                    N(Setting::RotationJitter, "Jitter"),
                    S(Switch::RandomBaseRotation, "Random Base Rotation"),
                    N(Setting::BaseRotation, "Base Rotation"),
                ],
            ));
            spec.push((
                None,
                vec![
                    N(Setting::RotationBehaviour, "Rotation Behaviour"),
                    N(Setting::RotationRoll, "Barrel Roll Control"),
                ],
            ));
        }
        EditorTab::DualBrush => {
            let on = primary.dual.is_some();
            spec.push((None, vec![Toggle(Control::DualEnabled, "Dual Brush Enabled", on)]));
            if on {
                spec.push((Some("Selected Dual Brush"), vec![Seg(Control::DualSelect, ["Primary", "Secondary"])]));
                spec.push((None, vec![C(Control::DualBlendMode, "Combine Blend Mode")]));
            }
        }
        // a dual brush paints dry: its tab says so in place of its settings
        EditorTab::WetMix if primary.dual.is_some() => {
            spec.push((Some(WET_MIX_OFF_FOR_DUAL), Vec::new()));
        }
        EditorTab::WetMix => {
            spec.push((
                None,
                vec![
                    N(Setting::Wetness, "Wetness"),
                    N(Setting::WetnessPressure, "Wetness Pressure Control"),
                    N(Setting::WetnessJitter, "Wetness Jitter"),
                ],
            ));
            spec.push((
                None,
                vec![
                    N(Setting::Attack, "Attack"),
                    N(Setting::AttackPressure, "Attack Pressure Control"),
                    N(Setting::AttackTilt, "Attack Tilt Control"),
                    N(Setting::AttackRoll, "Attack Barrel Roll Control"),
                    N(Setting::AttackJitter, "Attack Jitter"),
                ],
            ));
            spec.push((None, vec![N(Setting::Load, "Load")]));
        }
        EditorTab::ColourDynamics => {
            spec.push((
                None,
                vec![
                    N(Setting::ColourJitter, "Primary / Secondary Jitter"),
                    N(Setting::ColourPressure, "Primary / Secondary Pressure Control"),
                ],
            ));
            spec.push((
                None,
                vec![
                    N(Setting::HueJitter, "Hue Jitter"),
                    N(Setting::SaturationJitter, "Saturation Jitter"),
                    N(Setting::BrightnessJitter, "Brightness Jitter"),
                ],
            ));
        }
        EditorTab::General => {
            spec.push((None, vec![Name]));
            if b.mode != BrushMode::VectorStroke {
                spec.push((
                    None,
                    vec![
                        N(Setting::TiltThreshold, "Tilt Control Threshold"),
                        S(Switch::RollFromStart, "Barrel Roll Relative To Start Of Stroke"),
                    ],
                ));
            }
            spec.push((Some("Actions"), vec![B(Control::Reset, "Reset"), B(Control::Share, "Share")]));
        }
    }
    spec.into_iter()
        .map(|(title, rows)| {
            let rows: Vec<EditorRow> = rows.into_iter().map(|r| row(primary, b, r)).collect();
            let height = rows.iter().map(|r| r.height).sum::<f32>()
                + 2.0 * CARD_PAD
                + if title.is_some() { CARD_TITLE } else { 0.0 };
            EditorCard { title: title.map(str::to_owned), rows, height }
        })
        .collect()
}

fn row(primary: &BrushSettings, b: &BrushSettings, r: R) -> EditorRow {
    let make = |control: Control, label: &str, kind: RowKind, height: f32| EditorRow {
        control,
        label: label.to_owned(),
        kind,
        height,
    };
    match r {
        R::N(s, label) => {
            // the relative size is the first brush's
            let v = if s == Setting::RelativeDualSize { s.get(primary) } else { s.get(b) };
            make(number(s), label, RowKind::Slider { position: position_of(s, v), text: value_text(s, v) }, SLIDER_ROW)
        }
        R::S(s, label) => make(switch(s), label, RowKind::Toggle { on: s.get(b) }, ROW),
        R::Toggle(c, label, on) => make(c, label, RowKind::Toggle { on }, ROW),
        R::C(c, label) => {
            let value = match c {
                Control::BrushMode => b.mode.label().to_owned(),
                Control::BlendMode => blend_label(b.blend_mode),
                Control::GrainBlendMode => blend_label(b.grain_blend_mode),
                Control::DualBlendMode => blend_label(primary.dual_blend_mode),
                Control::LineCap => cap_label(b.line_cap).to_owned(),
                Control::LineJoin => join_label(b.line_join).to_owned(),
                _ => String::new(),
            };
            make(c, label, RowKind::Choice { value }, ROW)
        }
        R::Seg(c, labels) => {
            let chosen = match c {
                Control::GrainMode => u32::from(b.grain_mode == GrainMode::PerStroke),
                _ => 0,
            };
            make(c, "", RowKind::Segments { labels: labels.map(str::to_owned).to_vec(), chosen }, ROW)
        }
        R::Tex(kind) => {
            let id = match kind {
                TextureKind::Shape => b.shape.clone(),
                TextureKind::Grain => b.grain.clone(),
            };
            make(Control::Texture { kind }, "", RowKind::Texture { id }, TEXTURE_ROW)
        }
        R::Name => make(Control::Name, "Name", RowKind::Text { value: b.name.clone() }, ROW),
        R::B(c, label) => make(c, label, RowKind::Button, BUTTON_ROW),
    }
}

fn cap_label(c: LineCap) -> &'static str {
    match c {
        LineCap::Butt => "Butt",
        LineCap::Round => "Round",
        LineCap::Square => "Square",
    }
}

fn join_label(j: LineJoin) -> &'static str {
    match j {
        LineJoin::Miter => "Miter",
        LineJoin::Round => "Round",
        LineJoin::Bevel => "Bevel",
    }
}

/// The blend modes a picker lists: the six groups, and for a grain the two height modes after.
fn blend_groups(grain: bool) -> Vec<(Option<String>, Vec<BlendMode>)> {
    let mut out: Vec<(Option<String>, Vec<BlendMode>)> =
        BlendMode::GROUPS.iter().map(|(t, m)| (Some((*t).to_owned()), m.to_vec())).collect();
    if grain {
        out.push((Some("HEIGHT".to_owned()), vec![BlendMode::Height, BlendMode::LinearHeight]));
    }
    out
}

/// What a picker row lists, and which item is chosen (flat index).
pub fn choices(primary: &BrushSettings, b: &BrushSettings, control: Control) -> (Vec<ChoiceGroup>, Option<u32>) {
    let flat = |groups: Vec<(Option<String>, Vec<BlendMode>)>, chosen: BlendMode| {
        let idx = groups.iter().flat_map(|g| g.1.iter()).position(|m| *m == chosen).map(|i| i as u32);
        let groups = groups.into_iter().map(|(title, m)| ChoiceGroup {
            title,
            items: m.iter().map(|x| blend_label(*x)).collect(),
            icons: Vec::new(),
        });
        (groups.collect(), idx)
    };
    let plain =
        |items: Vec<&str>, chosen: usize| (vec![crate::choice_api::group(None, items, &[])], Some(chosen as u32));
    // the line's cap and join lists: their headings and each style's picture
    let styled = |title: &str, items: Vec<&str>, icons: &[Icon], chosen: usize| {
        (vec![crate::choice_api::group(Some(title), items, icons)], Some(chosen as u32))
    };
    match control {
        Control::BrushMode => plain(
            BrushMode::ALL.iter().map(|m| m.label()).collect(),
            BrushMode::ALL.iter().position(|m| *m == b.mode).unwrap_or(0),
        ),
        Control::BlendMode => flat(blend_groups(false), b.blend_mode),
        Control::GrainBlendMode => flat(blend_groups(true), b.grain_blend_mode),
        Control::DualBlendMode => flat(blend_groups(false), primary.dual_blend_mode),
        Control::LineCap => styled(
            crate::choice_api::CAP_STYLES,
            vec!["Butt", "Round", "Square"],
            &crate::choice_api::CAP_ICONS,
            b.line_cap as usize,
        ),
        Control::LineJoin => styled(
            crate::choice_api::JOIN_STYLES,
            vec!["Miter", "Round", "Bevel"],
            &crate::choice_api::JOIN_ICONS,
            b.line_join as usize,
        ),
        _ => (Vec::new(), None),
    }
}

/// A brush being edited, with the scratch pad.
#[derive(Clone, Debug)]
pub struct BrushEdit {
    /// The brush in the library: its collection and place.
    pub collection: usize,
    pub index: usize,
    pub working: BrushSettings,
    original: BrushSettings,
    kept_dual: Option<Box<BrushSettings>>,
    pub tab: EditorTab,
    /// The second brush's settings are shown.
    pub secondary: bool,
    /// The list a picker row opened, and the textures sheet.
    pub picker: Option<Control>,
    pub textures: Option<TextureKind>,
    /// The textures sheet's select mode, and the pictures selected in it (in the order tapped).
    pub texture_selecting: bool,
    pub texture_selected: Vec<String>,
    /// The textures sheet's search (kept across its tabs; gone as it closes).
    pub texture_search: String,
    scratch: Raster,
    stroke: Option<(StrokeBuilder, StrokePaint)>,
    strokes: u64,
    /// Changes whenever the scratch pad's picture does.
    pub scratch_version: u64,
}

impl BrushEdit {
    pub fn new(collection: usize, index: usize, brush: &BrushSettings) -> BrushEdit {
        BrushEdit {
            collection,
            index,
            working: brush.clone(),
            original: brush.clone(),
            kept_dual: None,
            tab: EditorTab::Stroke,
            secondary: false,
            picker: None,
            textures: None,
            texture_selecting: false,
            texture_selected: Vec::new(),
            texture_search: String::new(),
            scratch: Raster::new(1, 1),
            stroke: None,
            strokes: 0,
            scratch_version: 1,
        }
    }

    /// The brush as it was when the editor opened.
    pub fn original(&self) -> &BrushSettings {
        &self.original
    }

    /// The brush whose settings are shown: the first, or the second.
    pub fn target(&self) -> &BrushSettings {
        match (&self.working.dual, self.secondary) {
            (Some(d), true) => d,
            _ => &self.working,
        }
    }

    fn target_mut(&mut self) -> &mut BrushSettings {
        if self.secondary && self.working.dual.is_some() {
            // there is a second brush: nothing is made here
            return self.working.dual.get_or_insert_with(Default::default);
        }
        &mut self.working
    }

    /// The tabs shown for the brush.
    pub fn tabs(&self) -> Vec<EditorTab> {
        use EditorTab::*;
        if self.secondary {
            return vec![Stroke, Shape, Grain, Scatter, Size, Opacity, Rotation, DualBrush, General];
        }
        match self.working.mode {
            BrushMode::Pixel => EditorTab::ALL.to_vec(),
            BrushMode::VectorShape => vec![Stroke, Shape, Grain, Scatter, Size, Opacity, Rotation, General],
            BrushMode::VectorStroke => vec![Stroke, Scatter, Size, Opacity, General],
        }
    }

    pub fn select_tab(&mut self, tab: EditorTab) {
        if self.tabs().contains(&tab) {
            self.tab = tab;
            self.picker = None;
        }
    }

    /// Shows the first or the second brush's settings (when the dual brush is on).
    pub fn select_dual(&mut self, secondary: bool) {
        self.secondary = secondary && self.working.dual.is_some();
        if !self.tabs().contains(&self.tab) {
            self.tab = EditorTab::Stroke;
        }
    }

    pub fn cards(&self) -> Vec<EditorCard> {
        cards(&self.working, self.target(), self.tab, self.secondary)
    }

    /// A slider moved to `position` (0..1).
    pub fn set_slider(&mut self, control: Control, position: f32) {
        let Control::Number { index } = control else { return };
        let Some(s) = Setting::ALL.get(index as usize).copied() else { return };
        self.set_value(s, value_at(s, position));
    }

    /// A number typed into a slider's value (a tap on the value types into it, all of it chosen,
    /// as on every inspector slider; see [`typed_value`]): true when the text held one.
    pub fn type_slider(&mut self, control: Control, text: &str) -> bool {
        let Control::Number { index } = control else { return false };
        let Some(s) = Setting::ALL.get(index as usize).copied() else { return false };
        let Some(v) = typed_value(s, text) else { return false };
        self.set_value(s, v);
        true
    }

    /// Setting `s` set to `v` (the relative dual size on the first brush, the rest on the brush
    /// edited; the least and greatest sizes kept in order).
    fn set_value(&mut self, s: Setting, v: f32) {
        if s == Setting::RelativeDualSize {
            s.set(&mut self.working, v);
        } else {
            let b = self.target_mut();
            s.set(b, v);
            // the least and greatest sizes keep their order
            if s == Setting::MinSize && b.max_size < b.min_size {
                b.max_size = b.min_size;
            }
            if s == Setting::MaxSize && b.min_size > b.max_size {
                b.min_size = b.max_size;
            }
        }
    }

    pub fn set_toggle(&mut self, control: Control, on: bool) {
        match control {
            Control::Switch { index } => {
                if let Some(s) = Switch::ALL.get(index as usize).copied() {
                    s.set(self.target_mut(), on);
                }
            }
            Control::DualEnabled => {
                self.working.set_dual(on, &mut self.kept_dual);
                if !on {
                    self.secondary = false;
                }
            }
            _ => {}
        }
    }

    pub fn set_segment(&mut self, control: Control, index: u32) {
        match control {
            Control::GrainMode => {
                self.target_mut().grain_mode = if index == 1 { GrainMode::PerStroke } else { GrainMode::PerStamp };
            }
            Control::DualSelect => self.select_dual(index == 1),
            _ => {}
        }
    }

    pub fn choices(&self, control: Control) -> (Vec<ChoiceGroup>, Option<u32>) {
        choices(&self.working, self.target(), control)
    }

    /// Item `index` (counted across the groups) picked from a picker's list.
    pub fn choose(&mut self, control: Control, index: u32) {
        let i = index as usize;
        let mode_at = |grain: bool| blend_groups(grain).into_iter().flat_map(|g| g.1).nth(i);
        match control {
            Control::BrushMode => {
                if let Some(m) = BrushMode::ALL.get(i) {
                    self.target_mut().mode = *m;
                    if !self.tabs().contains(&self.tab) {
                        self.tab = EditorTab::Stroke;
                    }
                }
            }
            Control::BlendMode => {
                if let Some(m) = mode_at(false) {
                    self.target_mut().blend_mode = m;
                }
            }
            Control::GrainBlendMode => {
                if let Some(m) = mode_at(true) {
                    self.target_mut().grain_blend_mode = m;
                }
            }
            Control::DualBlendMode => {
                if let Some(m) = mode_at(false) {
                    self.working.dual_blend_mode = m;
                }
            }
            Control::LineCap => {
                self.target_mut().line_cap = match i {
                    0 => LineCap::Butt,
                    2 => LineCap::Square,
                    _ => LineCap::Round,
                };
            }
            Control::LineJoin => {
                self.target_mut().line_join = match i {
                    0 => LineJoin::Miter,
                    2 => LineJoin::Bevel,
                    _ => LineJoin::Round,
                };
            }
            _ => {}
        }
    }

    /// A shape or grain picture picked from the textures sheet (one we don't have changes
    /// nothing).
    pub fn set_texture(&mut self, kind: TextureKind, id: &str) {
        if textures::find(id).is_none_or(|t| t.kind != kind.engine()) {
            return;
        }
        let b = self.target_mut();
        match kind {
            TextureKind::Shape => id.clone_into(&mut b.shape),
            TextureKind::Grain => id.clone_into(&mut b.grain),
        }
    }

    pub fn rename(&mut self, name: &str) {
        let name = name.trim();
        if !name.is_empty() {
            name.clone_into(&mut self.working.name);
        }
    }

    /// Puts the brush back as it ships (one of ours), or as a new brush, keeping its id and name.
    pub fn reset(&mut self) {
        let (id, name) = (self.working.id.clone(), self.working.name.clone());
        let mut fresh = crate::brushes::BrushLibrary::factory(&id).unwrap_or_else(BrushSettings::new_brush);
        fresh.id = id;
        fresh.name = name;
        self.working = fresh;
        self.secondary = false;
        if !self.tabs().contains(&self.tab) {
            self.tab = EditorTab::Stroke;
        }
    }

    // ---- the scratch pad ----

    /// The pad is `width` × `height` pixels (its picture is cleared when the size changes).
    pub fn scratch_resize(&mut self, width: u32, height: u32) {
        let (w, h) = (width.clamp(1, 4096), height.clamp(1, 4096));
        if (self.scratch.width(), self.scratch.height()) != (w, h) {
            self.scratch = Raster::new(w, h);
            self.stroke = None;
            self.scratch_version += 1;
        }
    }

    pub fn scratch_clear(&mut self) {
        self.scratch.clear();
        self.stroke = None;
        self.scratch_version += 1;
    }

    pub fn scratch(&self) -> &Raster {
        &self.scratch
    }

    /// A stroke on the pad starts at (`x`, `y`) pad pixels, with the size slider's `size` pixels
    /// and `strength`, in `colour`.
    pub fn scratch_begin(&mut self, x: f32, y: f32, pressure: f32, size: f32, strength: f32, colour: Rgba) {
        self.strokes += 1;
        let colours = Colours { primary: colour, secondary: Rgba::from_rgb_hex(0x808080) };
        let builder = StrokeBuilder::new(&self.working, size, colours, self.strokes);
        let paint = StrokePaint::new(&self.scratch, colour, strength, &self.working, PaintMode::Paint);
        self.stroke = Some((builder, paint));
        self.scratch_to(x, y, pressure);
    }

    pub fn scratch_to(&mut self, x: f32, y: f32, pressure: f32) {
        let Some((builder, paint)) = self.stroke.as_mut() else { return };
        let dabs = builder.add(Sample::new(x, y, pressure));
        let r = paint.add_dabs(&dabs);
        if !r.is_empty() {
            paint.apply(&mut self.scratch, r);
            self.scratch_version += 1;
        }
    }

    pub fn scratch_end(&mut self) {
        if let Some((mut builder, mut paint)) = self.stroke.take() {
            let r = paint.add_dabs(&builder.finish());
            if !r.is_empty() {
                paint.apply(&mut self.scratch, r);
                self.scratch_version += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The editor on our Pressure Round (in the Legacy collection): the measured new-brush settings
    /// but its size pressure (80 %) and default size (10 %), as the captures' brush.
    fn edit() -> BrushEdit {
        let lib = crate::brushes::BrushLibrary::defaults();
        let (c, i) = lib.find("tooncraft.brush.pressure_round").unwrap();
        BrushEdit::new(c, i, lib.get(c, i).unwrap())
    }

    fn row<'a>(cards: &'a [EditorCard], label: &str) -> &'a EditorRow {
        cards.iter().flat_map(|c| c.rows.iter()).find(|r| r.label == label).unwrap()
    }

    #[test]
    fn the_stroke_tab_shows_the_measured_cards_and_values() {
        let e = edit();
        let cards = e.cards();
        let heights: Vec<f32> = cards.iter().map(|c| c.height).collect();
        // as measured: 54, 133, 241, 101, 195
        assert_eq!(heights, [54.0, 133.0, 241.0, 101.0, 195.0]);
        assert_eq!(row(&cards, "Brush Mode").kind, RowKind::Choice { value: "Pixel".into() });
        assert_eq!(row(&cards, "Spacing").kind, RowKind::Slider { position: 0.05, text: "10%".into() });
        assert_eq!(row(&cards, "Catch Up When Stroke Ends").kind, RowKind::Toggle { on: true });
        assert_eq!(row(&cards, "Blend Mode").kind, RowKind::Choice { value: "Normal".into() });
    }

    #[test]
    fn every_tab_has_its_cards() {
        let mut e = edit();
        let expect: [(EditorTab, &[f32]); 10] = [
            (EditorTab::Shape, &[331.0, 148.0]),
            (EditorTab::Grain, &[331.0, 227.0, 54.0, 133.0, 322.0]),
            (EditorTab::Scatter, &[180.0, 196.0]),
            (EditorTab::Size, &[70.0, 259.0, 148.0, 196.0]),
            (EditorTab::Opacity, &[163.0, 259.0, 100.0, 133.0, 133.0]),
            (EditorTab::Rotation, &[180.0, 133.0]),
            (EditorTab::DualBrush, &[54.0]),
            (EditorTab::WetMix, &[196.0, 322.0, 70.0]),
            (EditorTab::ColourDynamics, &[133.0, 196.0]),
            (EditorTab::General, &[54.0, 117.0, 137.0]),
        ];
        for (tab, heights) in expect {
            e.select_tab(tab);
            let got: Vec<f32> = e.cards().iter().map(|c| c.height).collect();
            assert_eq!(got, heights, "{tab:?}");
        }
        e.select_tab(EditorTab::Size);
        let cards = e.cards();
        assert_eq!(row(&cards, "Max Size").kind, RowKind::Slider { position: 511.0 / 4999.0, text: "512px".into() });
        assert_eq!(row(&cards, "Pressure Control").kind, RowKind::Slider { position: 0.9, text: "80%".into() });
        e.select_tab(EditorTab::General);
        let cards = e.cards();
        assert_eq!(
            row(&cards, "Tilt Control Threshold").kind,
            RowKind::Slider { position: 22.0 / 90.0, text: "22°".into() }
        );
        assert_eq!(row(&cards, "Name").kind, RowKind::Text { value: "Pressure Round".into() });
    }

    #[test]
    fn sliders_snap_to_zero_and_whole() {
        assert_eq!(value_at(Setting::SizePressure, 0.51), 0.0);
        assert!((value_at(Setting::SizePressure, 0.6) - 0.2).abs() < 1e-5);
        assert_eq!(value_at(Setting::Spacing, 0.51), 1.0);
        assert_eq!(value_at(Setting::GrainScale, 0.085), 1.0);
        assert!((value_at(Setting::FallOff, 0.01) - 0.01).abs() < 1e-6);
        let mut e = edit();
        e.set_slider(number(Setting::MinSize), 1.0);
        assert_eq!((e.working.min_size, e.working.max_size), (5000.0, 5000.0));
        e.set_slider(number(Setting::MaxSize), 0.0);
        assert_eq!((e.working.min_size, e.working.max_size), (1.0, 1.0));
    }

    #[test]
    fn a_value_typed_into_a_slider_is_read_in_the_units_it_shows_held_in_range() {
        let mut e = edit();
        e.select_tab(EditorTab::Size);
        // pixels for the sizes, with or without their unit; the least size keeps below the greatest
        assert!(e.type_slider(number(Setting::MaxSize), "300px"));
        assert!(e.type_slider(number(Setting::MinSize), " 40 "));
        assert_eq!((e.working.min_size, e.working.max_size), (40.0, 300.0));
        let cards = e.cards();
        assert_eq!(row(&cards, "Max Size").kind, RowKind::Slider { position: 299.0 / 4999.0, text: "300px".into() });
        assert!(e.type_slider(number(Setting::MinSize), "450"));
        assert_eq!((e.working.min_size, e.working.max_size), (450.0, 450.0));
        // percent for shares, typed exactly (no pull onto 0 or 100 % as a drag has), held in range
        assert!(e.type_slider(number(Setting::SizePressure), "2%"));
        assert!((e.working.size_pressure - 0.02).abs() < 1e-6, "{}", e.working.size_pressure);
        assert!(e.type_slider(number(Setting::SizePressure), "-300"));
        assert_eq!(e.working.size_pressure, Setting::SizePressure.range().0);
        // degrees for the angles
        e.select_tab(EditorTab::General);
        assert!(e.type_slider(number(Setting::TiltThreshold), "45°"));
        let RowKind::Slider { position, text } = row(&e.cards(), "Tilt Control Threshold").kind.clone() else {
            panic!("a slider")
        };
        assert!((position - 0.5).abs() < 1e-5 && text == "45°", "{position} {text}");
        // no number (or not a slider) changes nothing
        let before = e.working.clone();
        assert!(!e.type_slider(number(Setting::MaxSize), "big"));
        assert!(!e.type_slider(Control::Reset, "3"));
        assert_eq!(e.working, before);
    }

    #[test]
    fn toggles_choices_and_segments_change_the_brush() {
        let mut e = edit();
        e.set_toggle(switch(Switch::ShowGap), true);
        assert!(e.working.show_gap);
        let (groups, chosen) = e.choices(Control::BlendMode);
        assert_eq!(groups.len(), 6);
        assert_eq!(chosen, Some(0));
        e.choose(Control::BlendMode, 2);
        assert_eq!(e.working.blend_mode, BlendMode::Multiply);
        let (groups, _) = e.choices(Control::GrainBlendMode);
        assert_eq!(groups.len(), 7);
        e.set_segment(Control::GrainMode, 1);
        assert_eq!(e.working.grain_mode, GrainMode::PerStroke);
        e.choose(Control::BrushMode, 2);
        assert_eq!(e.tabs().len(), 5);
        e.select_tab(EditorTab::WetMix);
        assert_eq!(e.tab, EditorTab::Stroke);
    }

    #[test]
    fn the_wet_mix_tab_says_a_dual_brush_paints_dry() {
        let mut b = BrushSettings::new_brush();
        let wet = cards(&b, &b, EditorTab::WetMix, false);
        assert!(wet.len() > 1 && wet.iter().all(|c| c.title.as_deref() != Some(WET_MIX_OFF_FOR_DUAL)));
        b.dual = Some(Box::new(BrushSettings::new_brush()));
        let dry = cards(&b, &b, EditorTab::WetMix, false);
        assert_eq!(dry.len(), 1);
        assert_eq!(dry[0].title.as_deref(), Some(WET_MIX_OFF_FOR_DUAL));
        assert!(dry[0].rows.is_empty());
    }

    #[test]
    fn the_dual_brush_adds_its_cards_and_shows_the_second_brush() {
        let mut e = edit();
        e.select_tab(EditorTab::DualBrush);
        e.set_toggle(Control::DualEnabled, true);
        let heights: Vec<f32> = e.cards().iter().map(|c| c.height).collect();
        assert_eq!(heights, [54.0, 84.0, 54.0]);
        assert_eq!(row(&e.cards(), "Combine Blend Mode").kind, RowKind::Choice { value: "Multiply".into() });
        e.set_segment(Control::DualSelect, 1);
        assert!(e.secondary);
        assert_eq!(e.tabs().len(), 9);
        e.select_tab(EditorTab::Size);
        e.set_slider(number(Setting::Spacing), 0.5);
        // the second brush's size against the first's, named for what it sizes, a card of its own
        assert_eq!(row(&e.cards(), "Relative Secondary Brush Size").control, number(Setting::RelativeDualSize));
        assert_eq!(e.cards().first().map(|c| c.rows.len()), Some(1));
        e.select_tab(EditorTab::Stroke);
        e.set_slider(number(Setting::Spacing), 0.25);
        assert_eq!(e.working.dual.as_ref().map(|d| d.spacing), Some(0.5));
        assert_eq!(e.working.spacing, 0.1);
        e.select_tab(EditorTab::DualBrush);
        e.set_toggle(Control::DualEnabled, false);
        assert!(!e.secondary && e.working.dual.is_none());
    }

    #[test]
    fn reset_brings_back_our_brush_and_textures_must_be_ours() {
        let mut e = edit();
        e.set_slider(number(Setting::Spacing), 1.0);
        e.rename("  Mine ");
        e.set_texture(TextureKind::Shape, "tooncraft.texture.shape.leaf");
        e.set_texture(TextureKind::Shape, "tooncraft.texture.grain.paper");
        e.set_texture(TextureKind::Grain, "nobody.knows");
        assert_eq!(
            (e.working.shape.as_str(), e.working.grain.as_str()),
            ("tooncraft.texture.shape.leaf", "tooncraft.texture.grain.plain")
        );
        assert_eq!(e.working.name, "Mine");
        e.reset();
        assert_eq!(e.working.spacing, 0.1);
        assert_eq!(e.working.name, "Mine");
        assert_eq!(e.original().spacing, 0.1);
    }

    #[test]
    fn the_scratch_pad_takes_strokes_and_clears() {
        let mut e = edit();
        e.scratch_resize(200, 100);
        let v = e.scratch_version;
        e.scratch_begin(20.0, 50.0, 1.0, 20.0, 1.0, Rgba::WHITE);
        e.scratch_to(180.0, 50.0, 1.0);
        e.scratch_end();
        assert!(e.scratch_version > v);
        assert_eq!(e.scratch().pixel(100, 50), [255, 255, 255, 255]);
        e.scratch_clear();
        assert!(e.scratch().is_clear());
    }
}
