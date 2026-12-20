//! The editor's frame as both interfaces draw it: the theme's colours, the bars' sizes, and the
//! timeline's geometry (where a frame's cell is, which frame a point is on, how tall it is). In
//! interface units (points on the reference, dp on Android, egui points on the desktop).

use crate::alert::Bounds;

pub mod cards;
pub mod markers;
pub mod slider;

/// A theme's colours, `0xRRGGBB`: the dark one and the light one (Settings › Appearance › Theme),
/// [`DARK`] and [`LIGHT`]. Most are the foreground at some alpha over the ground they sit on,
/// worked out for each theme; `dim` and `frame_shade` are alphas, 0 … 255.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Theme {
    /// Behind the canvas and under the timeline's cells.
    pub background0: u32,
    /// Panels docked beside the canvas.
    pub background1: u32,
    /// The bars.
    pub background2: u32,
    /// Popovers and sheets.
    pub background3: u32,
    /// Cards.
    pub background4: u32,
    pub foreground: u32,
    /// Behind a thumbnail when Settings' Checker Pattern in Thumbnails is off: the dark theme's
    /// foreground, in either theme.
    pub thumbnail_paper: u32,
    /// An icon or label on the accent: a chosen tool's, a chosen tab's, the FX switch on.
    pub selected_foreground: u32,
    /// Icons and labels at rest (the foreground at 70 % over the bars), and an icon on a selected
    /// row.
    pub icon: u32,
    pub selected_icon: u32,
    /// Behind a chosen tool or button in the bars (the FX switch, the magnet, an open panel's
    /// button), and behind the loop button while the scene loops.
    pub highlight: u32,
    pub loop_highlight: u32,
    /// The accent and its shades: the current frame; a chosen option; a chosen tool or row.
    pub accent1: u32,
    pub accent2: u32,
    pub accent3: u32,
    /// A selected timeline row, and an unselected one; a row selected beside the selected one (the
    /// accent at its lightest over an unselected one's ground).
    pub row_selected: u32,
    pub row: u32,
    pub row_secondary: u32,
    /// The timeline ruler's ticks, and every fourth one.
    pub tick: u32,
    pub tick_strong: u32,
    /// A disabled button's icon.
    pub disabled: u32,
    /// The bone bar's back button (the foreground at 35 % over the bars).
    pub tool_back: u32,
    /// A popover's edge, a menu's separators.
    pub popover_border: u32,
    pub separator: u32,
    /// Menu labels.
    pub menu_label: u32,
    /// The slider's filled and empty track.
    pub slider_fill: u32,
    pub slider_track: u32,
    /// A drawing's later frames' strip in its cell.
    pub cell_hold: u32,
    /// The Layers panel's title, and a layer's type badge's disc on an unselected row (see
    /// [`badge_colours`] for any row).
    pub panel_title: u32,
    pub badge: u32,
    /// The checker behind a thumbnail.
    pub checker_light: u32,
    pub checker_dark: u32,
    /// A chosen drawing's grips and ring.
    pub retime: u32,
    /// Keyframe mode: the strip left of the property rows, their labels, a key's diamond and a
    /// picked key's fill.
    pub key_strip: u32,
    pub key_label: u32,
    pub key: u32,
    pub key_picked: u32,
    /// The text of lists and fields: a list's items, a segment's label, a value typed in.
    pub text: u32,
    /// A card in the side panel: its ground, title, a row's label, a slider's empty track; and a
    /// slider's knob on a card or sheet.
    pub card: u32,
    pub card_title: u32,
    pub label: u32,
    /// A mark on a card: a list's chevron, the Effects card's add button (the foreground at 90 %
    /// over the card).
    pub card_glyph: u32,
    pub card_track: u32,
    pub thumb: u32,
    /// A switch when off.
    pub toggle_off: u32,
    /// A text field on a card, and its edge.
    pub field: u32,
    pub field_border: u32,
    /// A segmented control's track, its chosen segment, and the line between two unchosen ones.
    pub segment_track: u32,
    pub segment_selected: u32,
    pub segment_divider: u32,
    /// An effect's row in the Effects card, and the disc behind its icon.
    pub effect_row: u32,
    pub effect_disc: u32,
    /// A card on a sheet (Settings, Export): its ground, a row's label, a value, a slider's empty
    /// track, the line between its parts.
    pub settings_card: u32,
    pub settings_label: u32,
    pub value: u32,
    pub settings_track: u32,
    pub settings_separator: u32,
    /// A chosen cell or tab on a sheet and a sheet's main button (the accent's second shade over a
    /// sheet); the label on it, and a chosen brush's name.
    pub chosen: u32,
    pub chosen_text: u32,
    pub chosen_name: u32,
    /// An unchosen tab's label on a sheet, and on the brush editor's rail.
    pub tab_text: u32,
    pub rail_label: u32,
    /// A plain button on a sheet's card, pressed, its label; the brush editor's buttons.
    pub button: u32,
    pub button_pressed: u32,
    pub button_text: u32,
    pub editor_button: u32,
    /// The onion skin's out-of-pegs buttons while their neighbour is on its pegs: a dot.
    pub peg_dot: u32,
    /// The brush editor's labels and a slider's empty track on its page.
    pub editor_label: u32,
    pub editor_track: u32,
    /// The brush editor's Cancel and Clear.
    pub quiet_button: u32,
    /// What brushes draw in on their previews and the brush editor's pad.
    pub ink: u32,
    /// Labels on a sheet or popover: a heading, a quieter one (a back button, a search field's
    /// hint), and quieter still.
    pub sheet_label: u32,
    pub secondary_label: u32,
    pub quiet_label: u32,
    /// A search field, a sheet's boxes and buttons; a box's edge and label.
    pub search: u32,
    pub box_edge: u32,
    pub box_label: u32,
    /// An edge on a sheet (a form's field, a popover's grabber, a small graph), and the ring round
    /// the second colour.
    pub outline: u32,
    pub swatch_ring: u32,
    /// The export's progress track.
    pub progress_track: u32,
    /// The brush preview's pad.
    pub pad: u32,
    /// Graphs (the pressure curve, the easing curves): the frame, the grid, the middle lines, the
    /// curve, its points, the Reset button under it.
    pub graph_edge: u32,
    pub graph_grid: u32,
    pub graph_middle: u32,
    pub curve: u32,
    pub curve_point: u32,
    pub curve_reset: u32,
    /// Black's alpha behind a sheet, and over the current frame's column outside the selected row.
    pub dim: u32,
    pub frame_shade: u32,
    /// The camera row's cell and the camera drawn in each of its frames.
    pub camera_cell: u32,
    pub camera_glyph: u32,
    /// A sound row's cells (the first accent at 15 % over the timeline's ground, 10 % in the light
    /// theme) and their waveforms (the first accent).
    pub sound_cell: u32,
    pub sound_wave: u32,
    /// The Transform Hierarchy popover's rows (the foreground at 5 % over the popover in the dark
    /// theme, the fourth background in the light), and what shows round them in its tree (the
    /// popover's ground in the dark theme, the tree's own in the light).
    pub hierarchy_row: u32,
    pub hierarchy_tree_ground: u32,
}

pub const DARK: Theme = Theme {
    background0: 0x141414,
    background1: 0x191919,
    background2: 0x1E1E1E,
    background3: 0x232323,
    background4: 0x282828,
    thumbnail_paper: 0xEEEEEE,
    foreground: 0xEEEEEE,
    selected_foreground: 0xEEEEEE,
    icon: 0xB0B0B0,
    selected_icon: 0xB0B0B0,
    highlight: 0x3C4F54,
    loop_highlight: 0x3C4F54,
    accent1: 0x7EC1D2,
    accent2: 0x57808A,
    accent3: 0x3C4F54,
    row_selected: 0x3F5257,
    row: 0x2D2D2D,
    row_secondary: 0x313B3D,
    tick: 0x696969,
    tick_strong: 0xD9D9D9,
    disabled: 0x4A4A4A,
    tool_back: 0x676767,
    popover_border: 0x373737,
    separator: 0x3C3C3E,
    menu_label: 0xC5C5C5,
    slider_fill: 0xEEEEEE,
    slider_track: 0x5C5C5C,
    cell_hold: 0x6B6B6B,
    panel_title: 0xD9D9D9,
    badge: 0x404040,
    checker_light: 0xFFFFFF,
    checker_dark: 0xD1D1D1,
    retime: 0x262626,
    key_strip: 0x232323,
    key_label: 0xCBCFD0,
    key: 0xEEEEEE,
    key_picked: 0x4F7279,
    text: 0xFFFFFF,
    card: 0x242424,
    card_title: 0xB2B2B2,
    label: 0xB5B5B5,
    card_glyph: 0xDADADA,
    card_track: 0x606060,
    thumb: 0xFFFFFF,
    toggle_off: 0x454545,
    field: 0x2E2E2E,
    field_border: 0x434343,
    segment_track: 0x383838,
    segment_selected: 0x737373,
    segment_divider: 0x4A4A4A,
    effect_row: 0x2D2D2D,
    effect_disc: 0x3A3A3A,
    settings_card: 0x2D2D2D,
    settings_label: 0xB5B5B5,
    value: 0xC0C0C0,
    settings_track: 0x676767,
    settings_separator: 0x404040,
    chosen: 0x59828C,
    chosen_text: 0xDFE3E4,
    chosen_name: 0xD0D8D9,
    tab_text: 0x898989,
    rail_label: 0x868686,
    button: 0x545454,
    button_pressed: 0x484848,
    button_text: 0xDFDFDF,
    editor_button: 0x505050,
    peg_dot: 0x505050,
    editor_label: 0xB3B3B3,
    editor_track: 0x636363,
    quiet_button: 0x282828,
    ink: 0xFFFFFF,
    sheet_label: 0xB0B0B0,
    secondary_label: 0x9D9D9D,
    quiet_label: 0x747474,
    search: 0x373737,
    box_edge: 0x4B4B4B,
    box_label: 0xB8B8B8,
    outline: 0x4C4C4C,
    swatch_ring: 0x555555,
    progress_track: 0x49494B,
    pad: 0x1A1A1A,
    graph_edge: 0x505050,
    graph_grid: 0x303030,
    graph_middle: 0x383838,
    curve: 0xFFFFFF,
    curve_point: 0xE6E6E6,
    curve_reset: 0x43565B,
    dim: 150,
    frame_shade: 153,
    camera_cell: 0x353535,
    camera_glyph: 0x575757,
    sound_cell: 0x242E31,
    sound_wave: 0x7EC1D2,
    hierarchy_row: 0x2D2D2D,
    hierarchy_tree_ground: 0x232323,
};

/// The light theme: the same frame in light greys, the foreground near black, and a chosen thing
/// in the full blue accent rather than a tint of it.
pub const LIGHT: Theme = Theme {
    background0: 0xB4B4B4,
    background1: 0xBEBEBE,
    background2: 0xC8C8C8,
    background3: 0xD2D2D2,
    background4: 0xE7E7E7,
    thumbnail_paper: 0xEEEEEE,
    foreground: 0x202020,
    selected_foreground: 0xFFFFFF,
    icon: 0x525252,
    selected_icon: 0xFFFFFF,
    highlight: 0x016EFA,
    loop_highlight: 0x78A4DC,
    accent1: 0x016EFA,
    accent2: 0x1F7CF3,
    accent3: 0x3D89EA,
    row_selected: 0x3D89EA,
    row: 0xC9C9C9,
    row_secondary: 0x5596EA,
    tick: 0x7C7C7C,
    tick_strong: 0x313131,
    disabled: 0xB2B2B2,
    tool_back: 0x8D8D8D,
    popover_border: 0xC0C0C0,
    separator: 0xC0C0C2,
    menu_label: 0x444444,
    slider_fill: 0x4D4D4D,
    slider_track: 0xA3A3A3,
    cell_hold: 0x797979,
    panel_title: 0x303030,
    badge: 0xB8B8B8,
    checker_light: 0xFFFFFF,
    checker_dark: 0xD1D1D1,
    retime: 0xE4F0FE,
    key_strip: 0xC8C8C8,
    key_label: 0x404040,
    key: 0x2F2F2F,
    key_picked: 0x6FA0DF,
    text: 0x000000,
    card: 0xCBCBCB,
    card_title: 0x535353,
    label: 0x535353,
    card_glyph: 0x313131,
    card_track: 0xA5A5A5,
    thumb: 0x4D4D4D,
    toggle_off: 0xB3B3B3,
    field: 0xC2C2C2,
    field_border: 0xB1B1B1,
    segment_track: 0xCFCFCF,
    segment_selected: 0xFFFFFF,
    segment_divider: 0xBEBEBE,
    effect_row: 0xD3D3D3,
    effect_disc: 0xC1C1C1,
    settings_card: 0xDBDBDB,
    settings_label: 0x585858,
    value: 0x4D4D4D,
    settings_track: 0xB0B0B0,
    settings_separator: 0xC8C8C8,
    chosen: 0x1E7DF2,
    chosen_text: 0xE9F2FE,
    chosen_name: 0xD2E5FC,
    tab_text: 0x797979,
    rail_label: 0x747474,
    button: 0xB6B6B6,
    button_pressed: 0xC1C1C1,
    button_text: 0x2F2F2F,
    editor_button: 0xBFBFBF,
    peg_dot: 0xBFBFBF,
    editor_label: 0x5C5C5C,
    editor_track: 0xB9B9B9,
    quiet_button: 0x858585,
    ink: 0x000000,
    sheet_label: 0x555555,
    secondary_label: 0x676767,
    quiet_label: 0x8B8B8B,
    search: 0xC0C0C0,
    box_edge: 0xADADAD,
    box_label: 0x505050,
    outline: 0xAEAEAE,
    swatch_ring: 0xA6A6A6,
    progress_track: 0xB2B2B2,
    pad: 0xB3B3B3,
    graph_edge: 0xBFBFBF,
    graph_grid: 0xDDDDDD,
    graph_middle: 0xD7D7D7,
    curve: 0x202020,
    curve_point: 0x2A2A2A,
    curve_reset: 0x4692F4,
    dim: 64,
    frame_shade: 26,
    camera_cell: 0xCACACA,
    sound_cell: 0xA2ADBB,
    sound_wave: 0x016EFA,
    camera_glyph: 0xA8A8A8,
    hierarchy_row: 0xE7E7E7,
    hierarchy_tree_ground: 0xC8C8C8,
};

/// The theme for Settings' Theme row: Light, or else Dark.
pub fn theme_of(light: bool) -> &'static Theme {
    if light { &LIGHT } else { &DARK }
}

/// `colour` at `alpha` over `ground` (`0xRRGGBB`), each channel rounded.
pub fn over(colour: u32, alpha: f32, ground: u32) -> u32 {
    let a = alpha.clamp(0.0, 1.0);
    let mix = |shift: u32| {
        let c = ((colour >> shift) & 0xFF) as f32;
        let g = ((ground >> shift) & 0xFF) as f32;
        ((c * a + g * (1.0 - a)).round() as u32).min(255) << shift
    };
    mix(16) | mix(8) | mix(0)
}

/// The bars round the canvas.
pub const TOP_BAR: f32 = 50.0;
pub const SIDE_BAR: f32 = 50.0;
/// Buttons in the bars, and the highlight of a chosen one (inset 3, corners 4).
pub const BUTTON: f32 = 50.0;
pub const HIGHLIGHT: f32 = 44.0;
pub const HIGHLIGHT_RADIUS: f32 = 4.0;
/// The right bar's undo and redo, from the bar's top.
pub const UNDO_Y: f32 = 342.0;
pub const REDO_Y: f32 = 392.0;
/// On a screen wider than this Projects, Library and Actions take the burger's place in the top
/// bar (and the size and strength sliders are short until [`SLIDER_SHORT_UNTIL`]).
pub const WIDE_SCREEN: f32 = 744.0;
/// The tool options in the top bar are compact (the narrow sizes and gaps, the small labels) on a
/// bar narrower than this, wide from it on: a screen between [`WIDE_SCREEN`] and this (a tablet's
/// portrait 800) shows the words with compact options, which leave the words clear.
pub const COMPACT_BAR: f32 = 1000.0;
/// The size and strength sliders: 206 wide (on a compact bar 0.8 of it, 165), and 130 (104) on a
/// screen under [`SLIDER_SHORT_BELOW`] or one between [`WIDE_SCREEN`] and [`SLIDER_SHORT_UNTIL`],
/// where Projects, Library and Actions take the bar's left.
pub const SLIDER_NARROW: f32 = 165.0;
pub const SLIDER_WIDE: f32 = 206.0;
pub const SLIDER_SHORT: f32 = 130.0;
pub const SLIDER_SHORT_BELOW: f32 = 586.0;
pub const SLIDER_SHORT_UNTIL: f32 = 792.0;
pub const SLIDER_COMPACT_FACTOR: f32 = 0.8;
pub const SLIDER_GAP: f32 = 6.0;
pub const SLIDER_THUMB: f32 = 30.0;
pub const SLIDER_TRACK: f32 = 4.0;
/// The fill tool's More button where the strength slider ends (narrow and wide screens), and its
/// gap from the Threshold slider before it.
pub const MORE_NARROW: f32 = 60.0;
pub const MORE_WIDE: f32 = 100.0;
pub const MORE_GAP: f32 = 6.0;
/// The transform tool's options in the top bar: buttons this wide and tall (centred on the bar),
/// this far apart between groups; a chosen one filled (in the theme's `accent2`) and rounded.
pub const OPTION_WIDTH: f32 = 60.0;
pub const OPTION_HEIGHT: f32 = 40.0;
pub const OPTION_GAP: f32 = 6.0;
pub const OPTION_RADIUS: f32 = 8.0;
/// On a bar [`COMPACT_BAR`] wide or wider the options are wider and further apart (chips 100
/// across at a pitch of 116, measured on the landscape bar); the transform tool's flips stay a
/// double button of two 60s, and the selection tool's Add and Subtract sit side by side.
pub const OPTION_WIDTH_WIDE: f32 = 100.0;
pub const OPTION_GAP_WIDE: f32 = 16.0;
/// The two sliders' gap, the fill tool's More's gap from its slider, the disclosure arrow's middle
/// before the first option and the labels' tab's left before it, and the labels' size (semibold
/// on a wide screen), narrow and wide.
pub const SLIDER_GAP_WIDE: f32 = 30.0;
pub const MORE_GAP_WIDE: f32 = 15.0;
pub const BAR_ARROW_BEFORE: f32 = 21.0;
pub const BAR_ARROW_BEFORE_WIDE: f32 = 48.0;
pub const BAR_TAB_BEFORE: f32 = 30.0;
pub const BAR_TAB_BEFORE_WIDE: f32 = 67.0;
pub const BAR_LABEL: f32 = 12.0;
pub const BAR_LABEL_WIDE: f32 = 17.0;

/// The top bar's tool options as laid out on a screen `width` wide (see [`COMPACT_BAR`]; the
/// sliders' width by [`slider_width`]).
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct BarLooks {
    pub slider_width: f32,
    pub slider_gap: f32,
    pub more_width: f32,
    pub more_gap: f32,
    /// From the disclosure arrow's middle to the first option's left.
    pub arrow_before: f32,
    /// From the labels' tab's left to the first option's left.
    pub tab_before: f32,
    pub label_size: f32,
    pub label_semibold: bool,
    pub option_width: f32,
    pub option_gap: f32,
}

#[uniffi::export]
pub fn bar_looks(width: f32) -> BarLooks {
    let wide = roomy_bar(width);
    BarLooks {
        slider_width: slider_width(width),
        slider_gap: if wide { SLIDER_GAP_WIDE } else { SLIDER_GAP },
        more_width: more_width(width),
        more_gap: if wide { MORE_GAP_WIDE } else { MORE_GAP },
        arrow_before: if wide { BAR_ARROW_BEFORE_WIDE } else { BAR_ARROW_BEFORE },
        tab_before: if wide { BAR_TAB_BEFORE_WIDE } else { BAR_TAB_BEFORE },
        label_size: if wide { BAR_LABEL_WIDE } else { BAR_LABEL },
        label_semibold: wide,
        option_width: if wide { OPTION_WIDTH_WIDE } else { OPTION_WIDTH },
        option_gap: if wide { OPTION_GAP_WIDE } else { OPTION_GAP },
    }
}

/// Whether a top bar `width` wide lays its tool options out wide (see [`COMPACT_BAR`]).
fn roomy_bar(width: f32) -> bool {
    width >= COMPACT_BAR
}

/// The right edge of the last option in a top bar whose right edge is at `bar_right`.
fn options_right(bar_right: f32) -> f32 {
    bar_right - FULLSCREEN - FULLSCREEN_INSET - 23.0
}

/// An option's place along the top bar: its left and width.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct OptionPlace {
    pub left: f32,
    pub width: f32,
}

/// The transform tool's options in a top bar whose right edge is at `bar_right` (the screen's
/// width): snapping, (with `scaling` the scaling mode, with `filter` the resizing filter,) flip
/// across and flip down (the flips one double button of two 60s).
#[uniffi::export]
pub fn transform_option_places(bar_right: f32, scaling: bool, filter: bool) -> Vec<OptionPlace> {
    let l = bar_looks(bar_right);
    let flip = options_right(bar_right) - 2.0 * OPTION_WIDTH;
    let before: u8 = 1 + u8::from(scaling) + u8::from(filter);
    let mut places: Vec<OptionPlace> = (1..=before)
        .rev()
        .map(|k| OptionPlace { left: flip - f32::from(k) * (l.option_gap + l.option_width), width: l.option_width })
        .collect();
    places.extend([
        OptionPlace { left: flip, width: OPTION_WIDTH },
        OptionPlace { left: flip + OPTION_WIDTH, width: OPTION_WIDTH },
    ]);
    places
}

/// The lefts of [`transform_option_places`].
#[uniffi::export]
pub fn transform_option_lefts(bar_right: f32, scaling: bool, filter: bool) -> Vec<f32> {
    transform_option_places(bar_right, scaling, filter).iter().map(|p| p.left).collect()
}

/// The selection tool's options in a top bar whose right edge is at `bar_right`: Add, Subtract,
/// the mode, Deselect and More, a gap between each (on a wide screen Add and Subtract side by
/// side).
#[uniffi::export]
pub fn selection_option_places(bar_right: f32) -> Vec<OptionPlace> {
    let l = bar_looks(bar_right);
    let w = l.option_width;
    let last = options_right(bar_right) - w;
    let mut lefts: Vec<f32> = (0..4u8).rev().map(|k| last - f32::from(k) * (l.option_gap + w)).collect();
    let subtract = lefts.first().copied().unwrap_or(last);
    let add = if roomy_bar(bar_right) { subtract - w } else { subtract - (l.option_gap + w) };
    lefts.insert(0, add);
    lefts.into_iter().map(|left| OptionPlace { left, width: w }).collect()
}

/// The lefts of [`selection_option_places`].
#[uniffi::export]
pub fn selection_option_lefts(bar_right: f32) -> Vec<f32> {
    selection_option_places(bar_right).iter().map(|p| p.left).collect()
}

/// The smudge tool's Liquify popover: its width, the room it leaves of the screen's height and
/// the most it grows to, its corners; its bar and the title on it; the rows' ground inset from
/// its sides; the mode rows, their highlight's inset and corners, the mode's icon box and label.
pub const LIQUIFY_WIDTH: f32 = 200.0;
pub const LIQUIFY_MARGIN: f32 = 140.0;
pub const LIQUIFY_MAX_HEIGHT: f32 = 530.0;
pub const LIQUIFY_RADIUS: f32 = 14.0;
pub const LIQUIFY_BAR: f32 = 50.0;
pub const LIQUIFY_TITLE: f32 = 20.0;
pub const LIQUIFY_TITLE_X: f32 = 16.0;
pub const LIQUIFY_SECTION_INSET: f32 = 7.0;
pub const LIQUIFY_MODE_ROW: f32 = 50.0;
pub const LIQUIFY_MODE_INSET: f32 = 18.0;
pub const LIQUIFY_MODE_RADIUS: f32 = 8.0;
pub const LIQUIFY_MODE_ICON: f32 = 50.0;
pub const LIQUIFY_MODE_LABEL: f32 = 16.0;

/// The mesh tool's add popover: its width, the room under its rows; its corners, its bar and the
/// title on it as Liquify's popover has them.
pub const MESH_POPOVER_WIDTH: f32 = 260.0;
pub const MESH_POPOVER_FOOT: f32 = 20.0;

/// The Liquify popover's height on a screen `screen_height` tall: the screen less its margin, at
/// most its greatest, never shorter than its bar.
pub fn liquify_height(screen_height: f32) -> f32 {
    (screen_height - LIQUIFY_MARGIN).clamp(LIQUIFY_BAR, LIQUIFY_MAX_HEIGHT)
}

/// The left of the smudge tool's Liquify button in a top bar whose right edge is at `bar_right`,
/// on a screen `width` wide: before the Size slider, a gap between.
#[uniffi::export]
pub fn liquify_option_left(bar_right: f32, width: f32) -> f32 {
    let l = bar_looks(width);
    let size_left = options_right(bar_right) - 2.0 * l.slider_width - l.slider_gap;
    size_left - l.more_gap - l.more_width
}

/// The path tool's options in a top bar whose right edge is at `bar_right`: Snapping and the Path
/// Mode, a gap between them.
#[uniffi::export]
pub fn path_option_places(bar_right: f32) -> Vec<OptionPlace> {
    let l = bar_looks(bar_right);
    let last = options_right(bar_right) - l.option_width;
    [last - (l.option_gap + l.option_width), last]
        .into_iter()
        .map(|left| OptionPlace { left, width: l.option_width })
        .collect()
}

/// The lefts of [`path_option_places`].
#[uniffi::export]
pub fn path_option_lefts(bar_right: f32) -> Vec<f32> {
    path_option_places(bar_right).iter().map(|p| p.left).collect()
}

/// The Soft Edge popover: its size, the title's place and size, the slider's place and height
/// (inset each side by the title's left), the value's size.
pub const SOFT_EDGE_WIDTH: f32 = 300.0;
pub const SOFT_EDGE_HEIGHT: f32 = 80.0;
pub const SOFT_EDGE_INSET: f32 = 14.0;
pub const SOFT_EDGE_TITLE: f32 = 20.0;
pub const SOFT_EDGE_SLIDER_TOP: f32 = 31.0;
pub const SOFT_EDGE_SLIDER_HEIGHT: f32 = 35.0;
pub const SOFT_EDGE_VALUE: f32 = 18.0;
/// Where the Soft Edge popover points: the screen's middle, this far below its top.
pub const SOFT_EDGE_Y: f32 = 60.0;
/// The More menu under the selection tool's More: its width and rows.
pub const SELECTION_MENU_WIDTH: f32 = 200.0;
pub const SELECTION_MENU_ROW: f32 = 44.0;

/// The tab the disclosure arrow opens under the top bar: its depth, how far the sliders drop into
/// it, and where their labels' middles sit from the bar's top.
pub const LABELS_TAB: f32 = 50.0;
pub const LABELS_SLIDER_DROP: f32 = 15.0;
pub const LABELS_TEXT_Y: f32 = 67.75;
/// The fullscreen button's size, its gap from the right edge and the top bar's top.
pub const FULLSCREEN: f32 = 42.0;
pub const FULLSCREEN_INSET: f32 = 4.0;

/// A window whose shorter side is under this (interface units) shows the canvas alone, as
/// fullscreen does, until it is made larger.
pub const FORCED_FULLSCREEN_BELOW: f32 = 500.0;

/// Whether the editor is held in fullscreen in a window `width` × `height` (interface units): its
/// shorter side under [`FORCED_FULLSCREEN_BELOW`] while it is a window that can be made larger
/// (`resizable`: a split or floating window on Android). A phone's whole screen is never held, as
/// nothing could make it larger, nor the desktop's window, which keeps the interface's least room
/// (`interface_size::LEAST_ROOM_SHORT`) and lays the whole editor out there.
#[uniffi::export]
pub fn forced_fullscreen(width: f32, height: f32, resizable: bool) -> bool {
    resizable && width.min(height) < FORCED_FULLSCREEN_BELOW
}

/// What the fullscreen button (or its key) says while the window holds the editor in
/// fullscreen: a title and a message, with OK.
#[uniffi::export]
pub fn forced_fullscreen_alert() -> crate::brush_api::Confirm {
    crate::brush_api::Confirm {
        title: "Window Too Small".to_owned(),
        message: "Make the window larger to leave fullscreen.".to_owned(),
        confirm: "OK".to_owned(),
    }
}

/// The Layers panel docked beside the right bar: its width, header and rows; in a row, the
/// thumbnail (inset from the row's top), the type badge, the name and the eye, from the panel's
/// left; the header's add button from the panel's left.
pub const PANEL_WIDTH: f32 = 300.0;
pub const PANEL_HEADER: f32 = 50.0;
pub const PANEL_ROW: f32 = 50.0;
/// A notice over the canvas (a fill's open area, the step an undo took back): shown whole for
/// `NOTICE_HOLD`, then faded out, easing in and out, over `NOTICE_SECONDS` (an undo's or a redo's
/// over `STEP_NOTICE_FADE`); its middle `NOTICE_Y` below the top bar, `NOTICE_HEIGHT` high with
/// corners of `NOTICE_RADIUS`, its words (`NOTICE_TEXT`, the foreground on the canvas's ground)
/// `NOTICE_PADDING` in from its sides.
pub const NOTICE_HOLD: f32 = 0.5;
pub const NOTICE_SECONDS: f32 = 2.0;
pub const STEP_NOTICE_FADE: f32 = 0.5;
/// A stroke wholly past its layer's area: its notice fades over this.
pub const OUTSIDE_NOTICE_FADE: f32 = 0.5;
pub const NOTICE_Y: f32 = 25.0;
pub const NOTICE_HEIGHT: f32 = 30.0;
pub const NOTICE_RADIUS: f32 = 10.0;
pub const NOTICE_PADDING: f32 = 10.0;
pub const NOTICE_TEXT: f32 = 16.0;

/// How opaque a notice is `elapsed` seconds after it showed, fading over `fade` seconds after
/// [`NOTICE_HOLD`]: 1 while held, then down to 0 along the system's ease-in-out curve.
pub fn notice_alpha(elapsed: f32, fade: f32) -> f32 {
    if !elapsed.is_finite() || elapsed <= NOTICE_HOLD {
        return 1.0;
    }
    if fade <= 0.0 || elapsed >= NOTICE_HOLD + fade {
        return 0.0;
    }
    let curve = tooncraft_engine::easing::Easing {
        controls: NOTICE_EASE,
        ..tooncraft_engine::easing::Easing::new(tooncraft_engine::easing::EaseKind::Custom)
    };
    (1.0 - curve.ease((elapsed - NOTICE_HOLD) / fade)).clamp(0.0, 1.0)
}

/// The fade's curve: the system's ease in and out, as a cubic's two control points.
pub const NOTICE_EASE: [[f32; 2]; 2] = [[0.42, 0.0], [0.58, 1.0]];

/// [`NOTICE_EASE`] for an interface's own animation: x1, y1, x2, y2.
#[uniffi::export]
pub fn notice_ease() -> Vec<f32> {
    let [[x1, y1], [x2, y2]] = NOTICE_EASE;
    vec![x1, y1, x2, y2]
}
pub const LAYER_THUMB: f32 = 40.0;
pub const LAYER_THUMB_X: f32 = 14.0;
pub const LAYER_THUMB_Y: f32 = 5.0;
pub const LAYER_BADGE: f32 = 22.0;
pub const LAYER_BADGE_X: f32 = 60.0;
pub const LAYER_NAME_X: f32 = 89.0;
/// A layer of no kind yet has no badge: its name sits 15 past the thumbnail (measured 69.5).
pub const LAYER_NAME_X_BARE: f32 = LAYER_THUMB_X + LAYER_THUMB + 15.0;
pub const LAYER_EYE_X: f32 = 248.0;
pub const PANEL_ADD_X: f32 = 242.0;
/// A row masked by the one under it (a Layers panel row or a timeline row): the arrow's column
/// (its left from the row's, its width and height; the arrow's 38-unit icon cut to it), its
/// colour's alpha over the foreground, and how far what follows moves right (the row's left margin
/// 5 in place of 14, the arrow, then a gap of 6).
pub const CLIP_ARROW_X: f32 = 5.0;
pub const CLIP_ARROW_WIDTH: f32 = 14.0;
pub const CLIP_ARROW_HEIGHT: f32 = 38.0;
pub const CLIP_ARROW_ALPHA: f32 = 0.7;
pub const CLIP_SHIFT: f32 = CLIP_ARROW_X + CLIP_ARROW_WIDTH + 6.0 - 14.0;
/// A group's row (a Layers panel row or a timeline row): its folding triangle's column (its left
/// from the row's and its width), and how far what follows moves right (the row's left margin 4 in
/// place of 14, the triangle, then a gap of 6). Rows in groups move right by `list_indent`.
pub const DISCLOSURE_X: f32 = 4.0;
pub const DISCLOSURE_WIDTH: f32 = 20.0;
pub const GROUP_SHIFT: f32 = DISCLOSURE_X + DISCLOSURE_WIDTH + 6.0 - 14.0;
/// The most a row moves right a level deeper in groups, and the width a list keeps clear of it.
pub const GROUP_INDENT: f32 = 12.0;
pub const GROUP_INDENT_KEEP: f32 = 190.0;
/// A group of rows' cell in the frames grid: the foreground at this alpha.
pub const GROUP_CELL_ALPHA: f32 = 0.15;
/// The camera drawn in each frame of the camera row's cell: the side of the icon's box (its glyph
/// about 23.5 × 21.5 of it) and how far above the row's middle its box sits.
pub const CAMERA_GLYPH_BOX: f32 = 44.0;
pub const CAMERA_GLYPH_RISE: f32 = 1.5;

/// How far a row `depth` levels deep in groups moves right in a list `width` wide whose deepest row
/// is `deepest` levels deep: each level as much as fits, at most [`GROUP_INDENT`].
#[uniffi::export]
pub fn list_indent(depth: u32, deepest: u32, width: f32) -> f32 {
    let room = (width - GROUP_INDENT_KEEP).max(0.0);
    let each = if deepest == 0 { GROUP_INDENT } else { GROUP_INDENT.min(room / deepest as f32) };
    (each * depth as f32).min(room)
}
/// Menus: their width, rows, the gap round a group's separator, the padding at the ends, and the
/// labels' left.
pub const MENU_WIDTH: f32 = 230.0;
pub const MENU_ROW: f32 = 38.0;
pub const MENU_GAP: f32 = 4.0;
pub const MENU_PAD: f32 = 8.0;
pub const MENU_LABEL_X: f32 = 53.0;
/// Menus of words alone (the easing kinds' menu, the timeline header's): the padding at their ends,
/// their labels' left, and, for one opened beside a list's row, how far right of the row it sits
/// (its middle on the row's middle).
pub const ACTION_MENU_PAD: f32 = 7.5;
pub const ACTION_LABEL_X: f32 = 17.5;
pub const ACTION_MENU_GAP: f32 = 14.5;

/// The card of a menu of words alone, `rows` rows of [`MENU_ROW`] `width` wide, opened beside a
/// list's row whose right edge is at `right` and middle at `middle`: [`ACTION_MENU_GAP`] right of
/// it, its middle on the row's.
#[uniffi::export]
pub fn side_menu_card(right: f32, middle: f32, width: f32, rows: u32) -> Bounds {
    let height = 2.0 * ACTION_MENU_PAD + rows as f32 * MENU_ROW;
    Bounds { x: right + ACTION_MENU_GAP, y: middle - height / 2.0, width, height }
}

/// A popover's margin from the screen's edges, and its arrow's size: the card stands this far off
/// its source, the arrow's half base one less.
pub const POPOVER_MARGIN: f32 = 10.0;
pub const POPOVER_ARROW: f32 = 14.0;

/// Where a popover's arrow points (its card on the other side of its source), or none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ArrowPoints {
    Down,
    Up,
    Left,
    Right,
    Nowhere,
}

/// A popover laid out: its card, where its arrow points and where its tip is (on the card's side
/// facing the source, [`POPOVER_ARROW`] − 1 out from it).
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct PopoverPlace {
    pub card: Bounds,
    pub arrow: ArrowPoints,
    pub tip_x: f32,
    pub tip_y: f32,
}

/// A popover `width` × `height` from `source` on a screen `screen_w` × `screen_h`, its arrow
/// pointing one of the `permitted` ways (first the most wanted). Each way puts the card centred on
/// the source's side facing it, [`POPOVER_ARROW`] off: pointing down above the source, up below
/// it, left right of it, right left of it (nowhere: on its middle). The way whose card shows most
/// within the screen less [`POPOVER_MARGIN`] wins (of equals, the one wanted first); its card is
/// then moved to lie within that, and has no arrow when its source ends up under it.
pub fn place_popover(
    source: Bounds,
    width: f32,
    height: f32,
    (screen_w, screen_h): (f32, f32),
    permitted: &[ArrowPoints],
) -> PopoverPlace {
    let m = POPOVER_MARGIN;
    let (lo_x, lo_y, hi_x, hi_y) = (m, m, (screen_w - m).max(m), (screen_h - m).max(m));
    let mid = (source.x + source.width / 2.0, source.y + source.height / 2.0);
    let candidate = |way: ArrowPoints| {
        let (px, py, fx, fy, dx, dy) = match way {
            ArrowPoints::Down => (mid.0, source.y, 0.5, 1.0, 0.0, -POPOVER_ARROW),
            ArrowPoints::Up => (mid.0, source.bottom(), 0.5, 0.0, 0.0, POPOVER_ARROW),
            ArrowPoints::Left => (source.right(), mid.1, 0.0, 0.5, POPOVER_ARROW, 0.0),
            ArrowPoints::Right => (source.x, mid.1, 1.0, 0.5, -POPOVER_ARROW, 0.0),
            ArrowPoints::Nowhere => (mid.0, mid.1, 0.5, 0.5, 0.0, 0.0),
        };
        let (px, py) = (px.clamp(lo_x, hi_x), py.clamp(lo_y, hi_y));
        let card = Bounds { x: px - fx * width + dx, y: py - fy * height + dy, width, height };
        let shown_w = (card.right().min(hi_x) - card.x.max(lo_x)).max(0.0);
        let shown_h = (card.bottom().min(hi_y) - card.y.max(lo_y)).max(0.0);
        (way, card, (px, py), shown_w * shown_h)
    };
    let ways = if permitted.is_empty() { &[ArrowPoints::Nowhere][..] } else { permitted };
    let mut best = candidate(ways.first().copied().unwrap_or(ArrowPoints::Nowhere));
    for way in ways.iter().skip(1) {
        let c = candidate(*way);
        if c.3 > best.3 {
            best = c;
        }
    }
    let (way, mut card, (px, py), _) = best;
    // kept within the margins: the bottom and right first, so a card too big keeps its top and left
    if card.bottom() > hi_y {
        card.y = hi_y - height;
    }
    if card.y < lo_y {
        card.y = lo_y;
    }
    if card.right() > hi_x {
        card.x = hi_x - width;
    }
    if card.x < lo_x {
        card.x = lo_x;
    }
    // the tip on the side facing the source, its base kept on the card
    let half = POPOVER_ARROW - 1.0;
    let along = |v: f32, start: f32, len: f32| {
        if len > 2.0 * half { v.clamp(start + half, start + len - half) } else { start + len / 2.0 }
    };
    let (tip_x, tip_y) = match way {
        ArrowPoints::Down => (along(px, card.x, width), card.bottom() + half),
        ArrowPoints::Up => (along(px, card.x, width), card.y - half),
        ArrowPoints::Left => (card.x - half, along(py, card.y, height)),
        ArrowPoints::Right => (card.right() + half, along(py, card.y, height)),
        ArrowPoints::Nowhere => (px, py),
    };
    // the source under the card (pushed onto it): no arrow
    let over = px > card.x - half && px < card.right() + half && py > card.y - half && py < card.bottom() + half;
    let inside = px > card.x && px < card.right() && py > card.y && py < card.bottom();
    let arrow = if way == ArrowPoints::Nowhere || (inside && over) { ArrowPoints::Nowhere } else { way };
    PopoverPlace { card, arrow, tip_x, tip_y }
}

/// A card put beside its source: its left, its arrow's tip across, and whether the arrow points
/// right (the card left of the source) or left (the card right of it).
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct BesidePlace {
    pub left: f32,
    pub tip_x: f32,
    pub arrow_right: bool,
}

/// A card `width` wide beside a source spanning `from`..`to` across: its arrow's tip `gap` off the
/// source's right side and the card `depth` past the tip (the arrow pointing left), or the same off
/// its left side (pointing right) when that shows more of the card within a screen `screen_width`
/// wide less `margin` each side; of equals the right side, the way wanted first. The rule of
/// [`place_popover`], down to its two ways beside the source.
#[uniffi::export]
pub fn beside_source(
    from: f32,
    to: f32,
    gap: f32,
    depth: f32,
    width: f32,
    screen_width: f32,
    margin: f32,
) -> BesidePlace {
    let after = BesidePlace { left: to + gap + depth, tip_x: to + gap, arrow_right: false };
    let before = BesidePlace { left: from - gap - depth - width, tip_x: from - gap, arrow_right: true };
    let (lo, hi) = (margin, (screen_width - margin).max(margin));
    let shown = |p: &BesidePlace| ((p.left + width).min(hi) - p.left.max(lo)).max(0.0);
    if !screen_width.is_finite() || shown(&after) >= shown(&before) { after } else { before }
}

/// The margin a tool's popover keeps from the screen's sides: a side bar and the usual 10.
pub const TOOL_POPOVER_MARGIN: f32 = SIDE_BAR + POPOVER_MARGIN;
/// The gap from the tool bar to the tip of the brush library's, Liquify's and Add Mesh's arrows.
pub const TOOL_POPOVER_TIP_GAP: f32 = 11.5;

/// The popovers opened from a tool on the tool bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ToolPopover {
    BrushLibrary,
    Liquify,
    AddShape,
    AddMesh,
}

/// Where `popover` goes on a screen `screen_width` wide: beside the tool bar on the side it shows
/// most on (see [`beside_source`]), so right of it, or left of it when the bar is at the screen's
/// right (left-handed); its arrow's tip off the bar by its gap.
#[uniffi::export]
pub fn tool_popover_place(popover: ToolPopover, screen_width: f32, left_handed: bool) -> BesidePlace {
    let library = crate::brush_api::brush_sizes();
    let (width, gap, depth) = match popover {
        ToolPopover::BrushLibrary => (library.library_width, TOOL_POPOVER_TIP_GAP, library.library_arrow_depth),
        ToolPopover::Liquify => (LIQUIFY_WIDTH, TOOL_POPOVER_TIP_GAP, library.library_arrow_depth),
        ToolPopover::AddMesh => (MESH_POPOVER_WIDTH, TOOL_POPOVER_TIP_GAP, library.library_arrow_depth),
        ToolPopover::AddShape => {
            let l = crate::path_api::shape_popover_looks();
            (l.width, l.arrow_gap, l.arrow_depth)
        }
    };
    let x = crate::appearance::editor_sides(screen_width, left_handed).tools_x;
    beside_source(x, x + SIDE_BAR, gap, depth, width, screen_width, TOOL_POPOVER_MARGIN)
}

/// The Layers panel's menus: its "+" (Layer, Group), a layer's actions (the selected layer tapped)
/// and the empty list's Paste.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PanelMenuKind {
    Add,
    Layer,
    Paste,
}

/// The "+" menu's width.
pub const ADD_MENU_WIDTH: f32 = 220.0;

/// A Layers panel menu `height` tall from `source` (the "+" button; the layer's row; the point
/// tapped) on a screen `screen_width` × `screen_height` (see [`place_popover`]): the "+" any way it
/// fits best (down, up, left, right; so beside the button on the left, under it left-handed), a
/// layer's actions left of its row (right of it left-handed), Paste left of the tap or else right.
#[uniffi::export]
pub fn panel_menu(
    kind: PanelMenuKind,
    source: Bounds,
    height: f32,
    screen_width: f32,
    screen_height: f32,
    left_handed: bool,
) -> PopoverPlace {
    use ArrowPoints as A;
    let (width, ways): (f32, &[ArrowPoints]) = match kind {
        PanelMenuKind::Add => (ADD_MENU_WIDTH, &[A::Down, A::Up, A::Left, A::Right, A::Nowhere]),
        PanelMenuKind::Layer if left_handed => (MENU_WIDTH, &[A::Left]),
        PanelMenuKind::Layer => (MENU_WIDTH, &[A::Right]),
        PanelMenuKind::Paste => (MENU_WIDTH, &[A::Right, A::Left]),
    };
    place_popover(source, width, height, (screen_width, screen_height), ways)
}

/// The timeline's menus: a row's (the selected row's header tapped) and those opened from a cell,
/// a group's cell or a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TimelineMenuKind {
    Row,
    Cell,
}

/// A timeline menu `width` × `height` from `source` on a screen `screen_width` × `screen_height`
/// (see [`place_popover`]): a row's right of the row's header (its source the header's first
/// [`TIMELINE_ROW`] down), its middle on the row's, moved up or down to stay on the screen; a
/// cell's above the cell, moved down to stay on it (over the cell, without its arrow, when there's
/// no room above). A menu taller than the screen less its [`POPOVER_MARGIN`]s has a card that
/// tall, its rows scrolling in it (a short window's row menu ran past its bottom, out of reach).
#[uniffi::export]
pub fn timeline_menu(
    kind: TimelineMenuKind,
    source: Bounds,
    width: f32,
    height: f32,
    screen_width: f32,
    screen_height: f32,
) -> PopoverPlace {
    let screen = (screen_width, screen_height);
    let height = height.min((screen_height - 2.0 * POPOVER_MARGIN).max(1.0));
    match kind {
        TimelineMenuKind::Row => {
            let header = Bounds { height: TIMELINE_ROW, ..source };
            place_popover(header, width, height, screen, &[ArrowPoints::Left])
        }
        TimelineMenuKind::Cell => place_popover(source, width, height, screen, &[ArrowPoints::Down]),
    }
}

/// A popover `width` × `height` over the point (`x`, `y`), its arrow pointing down at it, on a
/// screen `screen_width` × `screen_height`: centred over it, kept within the screen less
/// [`POPOVER_MARGIN`] (see [`place_popover`]): moved down onto the point, without its arrow, when
/// there's no room above it.
#[uniffi::export]
pub fn popover_above(x: f32, y: f32, width: f32, height: f32, screen_width: f32, screen_height: f32) -> PopoverPlace {
    let point = Bounds { x, y, width: 0.0, height: 0.0 };
    place_popover(point, width, height, (screen_width, screen_height), &[ArrowPoints::Down])
}

/// Where a popover stands and how big it is drawn: its left and top on the screen, and the scale
/// it is drawn at (1 whole; less on a screen too narrow for it).
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct FitPlace {
    pub left: f32,
    pub top: f32,
    pub scale: f32,
}

/// How far a card `width` × `height` is shrunk to fit `room_w` × `room_h`: 1 where it fits whole,
/// else the most that fits both ways (never 0, never more than 1, 1 for a card of no size).
fn fit_scale(width: f32, height: f32, room_w: f32, room_h: f32) -> f32 {
    let way = |size: f32, room: f32| {
        let room = if room.is_finite() { room.max(1.0) } else { f32::INFINITY };
        if size.is_finite() && size > room { room / size } else { 1.0 }
    };
    way(width, room_w).min(way(height, room_h))
}

/// A popover `width` × `height` over the point (`x`, `y`), `gap` above it, on a screen
/// `screen_width` wide: its middle over the point, kept [`POPOVER_MARGIN`] from the screen's sides;
/// drawn whole where it fits between them and between the screen's top margin and the gap, else
/// shrunk to fit (a phone held upright is narrower than the widest popovers, whose right part was
/// off the screen; a phone on its side may have less room above the bottom bar than they are tall).
#[uniffi::export]
pub fn popover_over_fit(x: f32, y: f32, width: f32, height: f32, gap: f32, screen_width: f32) -> FitPlace {
    let room = screen_width - 2.0 * POPOVER_MARGIN;
    let above = y - gap - POPOVER_MARGIN;
    let scale = fit_scale(width, height, room, above);
    let (w, h) = (width * scale, height * scale);
    let left = (x - w / 2.0).clamp(POPOVER_MARGIN, (screen_width - POPOVER_MARGIN - w).max(POPOVER_MARGIN));
    FitPlace { left, top: y - h - gap, scale }
}

/// The room kept between a field being typed into and the keyboard's top when the interface moves
/// up for it, and how long the move takes (up as the keyboard comes, down as it goes).
pub const KEYBOARD_GAP: f32 = 6.0;
pub const KEYBOARD_LIFT_SECONDS: f32 = 0.25;

/// How far the interface moves up so that the field being typed into, its bottom `field_bottom`
/// down it, shows above the keyboard, whose top is `keyboard_top` down it (both in its units, as
/// laid out before any move): its bottom [`KEYBOARD_GAP`] above the keyboard's top; none where it
/// shows so already (or no keyboard covers it).
#[uniffi::export]
pub fn keyboard_lift(field_bottom: f32, keyboard_top: f32) -> f32 {
    let lift = field_bottom + KEYBOARD_GAP - keyboard_top;
    if lift.is_finite() { lift.max(0.0) } else { 0.0 }
}

/// [`KEYBOARD_LIFT_SECONDS`], for the interfaces.
#[uniffi::export]
pub fn keyboard_lift_seconds() -> f32 {
    KEYBOARD_LIFT_SECONDS
}

/// A popover placed by [`popover_above`] and the scale it is drawn at (1 whole; less where the
/// screen less its [`POPOVER_MARGIN`]s is narrower or shorter than it): the card's place is the
/// shrunk card's.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct FitPopover {
    pub place: PopoverPlace,
    pub scale: f32,
}

/// [`popover_above`] for a popover that may be larger than the screen (a phone's, held either way):
/// one that fits between the screen's margins is placed whole as there; a larger one is shrunk to
/// fit them (both ways, in its proportions) and placed at that size, so none of it is off the screen.
#[uniffi::export]
pub fn popover_above_fit(x: f32, y: f32, width: f32, height: f32, screen_width: f32, screen_height: f32) -> FitPopover {
    let room = |side: f32| side - 2.0 * POPOVER_MARGIN;
    let scale = fit_scale(width, height, room(screen_width), room(screen_height));
    FitPopover { place: popover_above(x, y, width * scale, height * scale, screen_width, screen_height), scale }
}

/// The editor's menu (the top bar's burger; on a wide screen the bar's Actions): its card's width,
/// its arrow's depth and half its base, each row's icon (a box this big, its middle this far in)
/// and label (this far in, this big). The card hangs under the button by its arrow, centred on it
/// and kept 10 from the screen's sides.
pub const EDITOR_MENU_WIDTH: f32 = 200.0;
pub const EDITOR_MENU_ARROW: f32 = 14.0;
pub const EDITOR_MENU_ARROW_HALF: f32 = 13.0;
pub const EDITOR_MENU_ICON: f32 = 44.0;
pub const EDITOR_MENU_ICON_X: f32 = 27.0;
pub const EDITOR_MENU_LABEL_X: f32 = 53.5;
pub const EDITOR_MENU_LABEL: f32 = 16.3;

/// A row of the editor's menu: its label (the guides' and the ruler's say "Enable …" here; the
/// session's words say what a tap does now), its icon and its group (a line between groups).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EditorMenuRow {
    pub label: String,
    pub icon: crate::icons::Icon,
    pub group: u32,
    /// The side of the box its icon is drawn in (centred on the row's icon place), so that its ink
    /// is the size measured on that row.
    pub icon_box: f32,
}

/// The editor menu's rows: Projects and Library (not on a `wide` screen, whose bar shows them as
/// words); Export, Settings and Help; the two flips; the guides, the ruler and Edit Guides.
#[uniffi::export]
pub fn editor_menu(wide: bool) -> Vec<EditorMenuRow> {
    use crate::icons::Icon;
    // each icon's box: the reference's ink measures 22 × 18 (the folders), 17 × 22 (Export),
    // 22 × 22 (Settings, Help, Ruler), 20 × 20 (the flips), 21 × 21 (the grid), 21 × 18 (Edit
    // Guides); our drawings reach those in these boxes
    let groups: [&[(&str, Icon, f32)]; 4] = [
        &[("Projects", Icon::ActionGroup, 44.0), ("Library", Icon::ActionGroup, 44.0)],
        &[("Export", Icon::ActionShare, 40.0), ("Settings", Icon::SettingsGeneral, 37.0), ("Help", Icon::Help, 44.0)],
        &[("Flip Canvas X", Icon::FlipAcross, 37.0), ("Flip Canvas Y", Icon::FlipDown, 37.0)],
        &[
            ("Enable Guides", Icon::Guides, 42.0),
            ("Enable Ruler", Icon::Ruler, 36.0),
            ("Edit Guides", Icon::Properties, 44.0),
        ],
    ];
    let skip = usize::from(wide);
    let shown = groups.iter().skip(skip).enumerate();
    shown
        .flat_map(|(g, rows)| {
            rows.iter().map(move |(label, icon, side)| EditorMenuRow {
                label: (*label).to_owned(),
                icon: *icon,
                group: g as u32,
                icon_box: *side,
            })
        })
        .collect()
}

/// The editor menu's rows with `plugins` after them, the rows plugins put there (their menu items
/// and filters, `docs/plugins.md`): a group of their own, each with the plugins' icon. With none,
/// the menu is as it always is.
#[uniffi::export]
pub fn editor_menu_with(wide: bool, plugins: Vec<String>) -> Vec<EditorMenuRow> {
    let mut rows = editor_menu(wide);
    let group = rows.last().map_or(0, |r| r.group + 1);
    rows.extend(plugins.into_iter().map(|label| EditorMenuRow {
        label,
        icon: crate::icons::Icon::SettingsPlugins,
        group,
        icon_box: 37.0,
    }));
    rows
}

/// [`editor_menu_card`] for the menu with `plugins` rows of the plugins' after the app's own.
#[uniffi::export]
pub fn editor_menu_card_with(anchor_x: f32, bar_bottom: f32, screen_width: f32, wide: bool, plugins: u32) -> Bounds {
    let mut card = editor_menu_card(anchor_x, bar_bottom, screen_width, wide);
    if plugins > 0 {
        card.height += plugins as f32 * MENU_ROW + 2.0 * MENU_GAP + 1.0;
    }
    card
}

/// A word of the wide top bar (the menu's first items, then Actions): its label centred in a frame
/// from `x`, `width` across, the bar's height.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BarWord {
    pub label: String,
    pub x: f32,
    pub width: f32,
}

/// The wide top bar's words where they were measured: Projects, Library and Actions in frames 72,
/// 63 and 67 across from x 20, 111 and 194 (Actions' middle at 227.5, where its menu's arrow points).
#[uniffi::export]
pub fn wide_bar_words() -> Vec<BarWord> {
    [("Projects", 20.0, 72.0), ("Library", 111.0, 63.0), ("Actions", 194.0, 67.0)]
        .into_iter()
        .map(|(label, x, width)| BarWord { label: label.to_owned(), x, width })
        .collect()
}

/// The editor menu's card under the button whose middle is `anchor_x`, on a bar whose bottom is at
/// `bar_bottom`, on a screen `screen_width` wide (`wide`: the Actions menu, without Projects and
/// Library); its arrow's tip is at (`anchor_x`, `bar_bottom`).
#[uniffi::export]
pub fn editor_menu_card(anchor_x: f32, bar_bottom: f32, screen_width: f32, wide: bool) -> Bounds {
    let rows = editor_menu(wide);
    let groups = rows.last().map_or(0, |r| r.group + 1);
    let height =
        2.0 * MENU_PAD + rows.len() as f32 * MENU_ROW + groups.saturating_sub(1) as f32 * (2.0 * MENU_GAP + 1.0);
    let right = (screen_width - EDITOR_MENU_WIDTH - 10.0).max(10.0);
    let x = (anchor_x - EDITOR_MENU_WIDTH / 2.0).clamp(10.0, right);
    Bounds { x, y: bar_bottom + EDITOR_MENU_ARROW, width: EDITOR_MENU_WIDTH, height }
}

/// The segmented control's labels (the Properties panel's tabs, the onion skin's, the loop's and
/// the easing curve's choices): every label medium at this size, as the New Project sheet's and the
/// Library's (the reference's 13-point labels measure 6 % narrower than this face's at 13.25).
pub const SEGMENT_LABEL: f32 = crate::projects::SEGMENT_TEXT_SIZE;

/// The onion skin popover's grey labels: the counts' names ("Previous Drawings", "Next Drawings")
/// and Opacity (the reference's measure 118, 92 and 48.5 points across, this face's at 13).
pub const ONION_LABEL: f32 = 13.0;
/// The onion skin's out-of-pegs buttons, each neighbour on its pegs: a grey dot this wide (as
/// measured, 14 points in the 40-point button; a neighbour off its pegs shows the PegsOn icon).
pub const ONION_PEG_DOT: f32 = 14.0;

/// The timeline.
pub const TIMELINE_HEADER: f32 = 50.0;
pub const TIMELINE_RULER: f32 = 30.0;
pub const TIMELINE_ROW: f32 = 50.0;
pub const TIMELINE_BOTTOM: f32 = 44.0;
pub const LAYER_COLUMN: f32 = 220.0;
/// A timeline row's eye, from the row's left.
pub const ROW_EYE_X: f32 = 168.0;
pub const FRAME_WIDTH: f32 = 80.0;
pub const MIN_FRAME_WIDTH: f32 = 0.0001;
pub const MAX_FRAME_WIDTH: f32 = 160.0;
/// Below this frame width the ruler labels whole seconds, and below the next there are no
/// thumbnails.
pub const DISCRETE_FRAME_WIDTH: f32 = 20.0;
pub const THUMBNAIL_FRAME_WIDTH: f32 = 10.0;
/// The cells start this far in.
pub const CELL_INSET: f32 = 1.0;
/// The rows' area is at most this tall before it scrolls.
pub const ROWS_CAP: f32 = 200.0;
/// The cells' corners, at most.
pub const CELL_RADIUS: f32 = 4.0;
/// The header's icon buttons' width, its scene and fps buttons' widths and the space between them.
/// The scene button is as wide as its title and [`TITLE_PAD`], at most [`SCENE_MOST`] ("Scene 1"
/// 70); the fps button's width is fixed.
pub const HEADER_BUTTON: f32 = 50.0;
pub const SCENE_WIDTH: f32 = 70.0;
pub const TITLE_PAD: f32 = 12.0;
pub const SCENE_MOST: f32 = 200.0;
pub const FPS_WIDTH: f32 = 55.0;
pub const TITLES_SPACE: f32 = 25.0;

/// The timeline's height: the header alone when collapsed; else the header, ruler and bottom bar
/// with the rows (the layers and the paper's row), up to the cap.
#[uniffi::export]
pub fn timeline_height(rows: u32, expanded: bool) -> f32 {
    timeline_height_with_keys(rows, 0, expanded)
}

/// As [`timeline_height`], with keyframe mode's `key_rows` property rows under the selected row.
#[uniffi::export]
pub fn timeline_height_with_keys(rows: u32, key_rows: u32, expanded: bool) -> f32 {
    timeline_height_with_markers(rows, key_rows, false, expanded)
}

/// As [`timeline_height_with_keys`], the ruler taller while the scene has frame `markers` (a
/// strip of them over its numbers).
#[uniffi::export]
pub fn timeline_height_with_markers(rows: u32, key_rows: u32, markers: bool, expanded: bool) -> f32 {
    timeline_height_dragged(rows, key_rows, markers, expanded, None, 0.0)
}

/// A timeline dragged to a height (by its header) keeps its rows' area at most at what that height
/// leaves beside its bars, the height at most [`DRAGGED_SHARE`] of the editor's less
/// [`DRAGGED_ROOM`], the rows' area at least [`DRAGGED_LEAST`] (one row).
pub const DRAGGED_ROOM: f32 = 100.0;
pub const DRAGGED_SHARE: f32 = 0.9;
pub const DRAGGED_LEAST: f32 = 50.0;

/// The most the rows' area takes: [`ROWS_CAP`], or for a timeline `dragged` to a height in an
/// editor `view` high (interface units) what that leaves beside the bars (the ruler taller with
/// `markers`).
#[uniffi::export]
pub fn rows_cap(dragged: Option<f32>, view: f32, markers: bool) -> f32 {
    let Some(height) = dragged.filter(|h| h.is_finite()) else { return ROWS_CAP };
    let bars = TIMELINE_HEADER + markers::ruler_height(markers) + TIMELINE_BOTTOM;
    let most = if view.is_finite() { (view - DRAGGED_ROOM) * DRAGGED_SHARE } else { height };
    (height.min(most) - bars).max(DRAGGED_LEAST)
}

/// As [`timeline_height_with_markers`], for a timeline `dragged` to a height (none: its own) in an
/// editor `view` high: the rows' area up to [`rows_cap`].
#[uniffi::export]
pub fn timeline_height_dragged(
    rows: u32,
    key_rows: u32,
    markers: bool,
    expanded: bool,
    dragged: Option<f32>,
    view: f32,
) -> f32 {
    if !expanded {
        return TIMELINE_HEADER;
    }
    let content = rows as f32 * TIMELINE_ROW + key_rows as f32 * KEY_ROW;
    TIMELINE_HEADER + markers::ruler_height(markers) + TIMELINE_BOTTOM + content.min(rows_cap(dragged, view, markers))
}

/// A scrolled area's offset, kept between none and how far its `content` overflows the `visible`
/// height (none while it fits; a bad number goes back to none).
#[uniffi::export]
pub fn scroll_within(scroll: f32, content: f32, visible: f32) -> f32 {
    let most = if content.is_finite() && visible.is_finite() { (content - visible).max(0.0) } else { 0.0 };
    if scroll.is_finite() { scroll.clamp(0.0, most) } else { 0.0 }
}

/// A list let go while moving glides on (as every scrolling list does on the reference), its speed
/// falling to this share of itself each millisecond (a scroll view's usual slowing), until it is
/// slower than [`FLING_STOP`] units a second.
pub const FLING_DECAY: f32 = 0.998;
pub const FLING_STOP: f32 = 20.0;
/// A drag's speed at its release is how far it went over its last stretch this long (seconds);
/// none when it was held still that long before letting go.
pub const FLING_WINDOW: f64 = 0.1;
/// The fastest a glide starts (units a second).
pub const FLING_MOST: f32 = 8000.0;

/// How fast a drag was going as it was let go, from its `times` (seconds, by any clock) and the
/// `offsets` it had scrolled by then (units, one for each time; the last the release), in units a
/// second: 0 for a drag held still before letting go or too short to tell.
#[uniffi::export]
pub fn fling_velocity(times: Vec<f64>, offsets: Vec<f32>) -> f32 {
    let samples: Vec<(f64, f32)> =
        times.into_iter().zip(offsets).filter(|(t, x)| t.is_finite() && x.is_finite()).collect();
    let Some(&(end, last)) = samples.last() else { return 0.0 };
    // held still for the whole stretch before the release: no glide
    let still_since = samples.iter().rev().take_while(|&&(_, x)| x == last).last().map_or(end, |&(t, _)| t);
    if end - still_since >= FLING_WINDOW {
        return 0.0;
    }
    // from the first sample of the last stretch (the one before it, where the stretch has one)
    let from = samples.iter().position(|&(t, _)| end - t <= FLING_WINDOW).unwrap_or(0);
    let from = if from + 1 >= samples.len() { from.saturating_sub(1) } else { from };
    let Some(&(start, first)) = samples.get(from) else { return 0.0 };
    let dt = end - start;
    if dt < 0.005 {
        return 0.0;
    }
    let v = ((last - first) as f64 / dt) as f32;
    if v.is_finite() { v.clamp(-FLING_MOST, FLING_MOST) } else { 0.0 }
}

/// One step of a glide going `velocity` units a second, `dt` seconds on: how far it goes in that
/// time, and its speed after (0 once it has stopped).
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct FlingStep {
    pub distance: f32,
    pub velocity: f32,
}

#[uniffi::export]
pub fn fling_step(velocity: f32, dt: f32) -> FlingStep {
    if !(velocity.is_finite() && dt.is_finite()) || velocity.abs() < FLING_STOP {
        return FlingStep { distance: 0.0, velocity: 0.0 };
    }
    let dt = dt.clamp(0.0, 0.1);
    let ln = FLING_DECAY.ln() * 1000.0;
    let kept = (ln * dt).exp();
    let distance = velocity * (kept - 1.0) / ln;
    let after = velocity * kept;
    FlingStep { distance, velocity: if after.abs() < FLING_STOP { 0.0 } else { after } }
}

/// The timeline's rows scrolled up and down: `rows` rows (the paper's among them) and keyframe
/// mode's `key_rows` property rows in a `visible` height (past the cap the rows' area scrolls).
#[uniffi::export]
pub fn rows_scroll(scroll: f32, rows: u32, key_rows: u32, visible: f32) -> f32 {
    scroll_within(scroll, rows as f32 * TIMELINE_ROW + key_rows as f32 * KEY_ROW, visible)
}

/// The tool bar's height for its `buttons` (or the bone or mesh tools'): shorter, the bar scrolls.
#[uniffi::export]
pub fn tool_bar_content(buttons: u32) -> f32 {
    buttons as f32 * BUTTON
}

/// The other side bar's height down to redo: shorter, the bar scrolls.
#[uniffi::export]
pub fn other_bar_content() -> f32 {
    REDO_Y + BUTTON
}

/// Keyframe mode's property rows: their height, the strip before them, the label's left, the
/// remove cross's box left, a key's diamond (its side across the corners) and the curves button's
/// left in the bottom bar.
pub const KEY_ROW: f32 = 30.0;
pub const KEY_INSET: f32 = 16.0;
pub const KEY_LABEL_X: f32 = 33.0;
pub const KEY_CROSS_X: f32 = 192.0;
pub const KEY_DIAMOND: f32 = 15.0;
pub const CURVES_X: f32 = 352.0;
/// The bottom bar's keyframe buttons' widths: Add Keyframe, Delete Keyframe.
pub const ADD_KEY_WIDTH: f32 = 115.0;
pub const DELETE_KEY_WIDTH: f32 = 132.0;

/// The left edge of frame `frame`'s cell from the cells' left, scrolled by `scroll`.
#[uniffi::export]
pub fn frame_x(frame: u32, frame_width: f32, scroll: f32) -> f32 {
    CELL_INSET + frame_width * (frame.max(1) - 1) as f32 - scroll
}

/// How far the frames grid scrolls at most, frames `frame_width` wide, in a scene of `length`
/// frames, the grid `width` wide on the screen: its content is as wide as the scene's frames or the
/// frames that fit in view, whichever is more, and room for
/// [`tooncraft_engine::timeline::ROOM_PAST_END`] more past them; scrolled to the most, the view
/// shows the content's end. Every scroll of the grid (a drag, a glide, a pinch, the wheel, a drag's
/// scroll near the grid's side) stops there.
#[uniffi::export]
pub fn timeline_scroll_most(frame_width: f32, length: u32, width: f32) -> f32 {
    let fw = if frame_width.is_finite() && frame_width > 0.0 { frame_width } else { FRAME_WIDTH };
    let width = if width.is_finite() { width.max(0.0) } else { 0.0 };
    let in_view = (width / fw).ceil().min(u32::MAX as f32) as u32;
    let frames = length.max(in_view).saturating_add(tooncraft_engine::timeline::ROOM_PAST_END);
    (CELL_INSET + fw * frames as f32 - width).max(0.0)
}

/// `scroll` kept within the frames grid's reach (see [`timeline_scroll_most`]); a number that
/// isn't one goes back to the start.
#[uniffi::export]
pub fn timeline_scroll_kept(scroll: f32, frame_width: f32, length: u32, width: f32) -> f32 {
    if scroll.is_finite() { scroll.clamp(0.0, timeline_scroll_most(frame_width, length, width)) } else { 0.0 }
}

/// The frames grid's scroll once the current frame is `frame` (asked whenever it changes, by the
/// step buttons, the start and end buttons, playback or anything else, and when the timeline first
/// shows): while the frame's column ([`current_frame_box`]) lies wholly outside the grid `width`
/// wide scrolled by `scroll`, the grid pages to it, the column at the grid's left edge; the first
/// time (`first`) it is put in the middle instead. A column partly in view, or in view, leaves the
/// scroll as it is. Kept within the grid's reach ([`timeline_scroll_kept`]).
#[uniffi::export]
pub fn timeline_follow(frame: u32, frame_width: f32, scroll: f32, width: f32, length: u32, first: bool) -> f32 {
    let fw = if frame_width.is_finite() && frame_width > 0.0 { frame_width } else { FRAME_WIDTH };
    let width = if width.is_finite() { width.max(0.0) } else { 0.0 };
    let scroll = timeline_scroll_kept(scroll, fw, length, width);
    let column = current_frame_box(frame_x(frame, fw, scroll), fw, 0.0);
    if column.x + column.width > 0.0 && column.x < width {
        return scroll;
    }
    // the column's left in the grid's content
    let left = column.x + scroll;
    let to = if first { (left - width / 2.0).max(0.0) } else { left };
    timeline_scroll_kept(to, fw, length, width)
}

/// The frame under `x` (from the cells' left, scrolled by `scroll`), from 1.
#[uniffi::export]
pub fn frame_at(x: f32, frame_width: f32, scroll: f32) -> u32 {
    let w = if frame_width.is_finite() && frame_width > 0.0 { frame_width } else { FRAME_WIDTH };
    let f = ((x + scroll - CELL_INSET) / w).floor();
    if f.is_finite() && f >= 0.0 { (f as u32).saturating_add(1) } else { 1 }
}

/// How many frames apart the ruler's numbers are, frames `frame_width` wide in a scene of `fps`:
/// every frame while the frames are [`DISCRETE_FRAME_WIDTH`] wide or more; narrower, whole seconds,
/// as many of them as keep the numbers that far apart.
#[uniffi::export]
pub fn ruler_label_stride(frame_width: f32, fps: u32) -> u32 {
    if !(frame_width.is_finite() && frame_width > 0.0) || frame_width >= DISCRETE_FRAME_WIDTH {
        return 1;
    }
    let fps = fps.max(1);
    let seconds = (DISCRETE_FRAME_WIDTH / (frame_width * fps as f32)).floor();
    let seconds = if seconds.is_finite() && seconds >= 1.0 { seconds.min(u32::MAX as f32) as u32 } else { 1 };
    seconds.saturating_mul(fps)
}

/// What the ruler shows over a stretch of the cells `width` wide, scrolled by `scroll`: each
/// frame's tick at its cell's left edge (every fourth brighter) unless the ticks run together, and
/// the frames whose numbers show (see [`ruler_label_stride`]). Never more marks than fit.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct RulerMarks {
    /// The frames whose ticks show, from the first in view.
    pub ticks: Vec<u32>,
    /// The ticks are too close to tell apart (each [`RULER_TICK`] wide): one band of them in place
    /// of each.
    pub band: bool,
    /// The frames whose numbers show, each centred on its cell.
    pub labels: Vec<u32>,
    /// The most room a number may take: up to a little short of the next one (cut short past it).
    pub label_room: f32,
}

/// A ruler tick's width.
pub const RULER_TICK: f32 = 2.0;

/// A ruler number is at most this much narrower than the stretch from it to the next.
pub const LABEL_GAP: f32 = 4.0;

/// [`LABEL_GAP`], for the interfaces (the numbers also keep this clear of the current frame's).
#[uniffi::export]
pub fn label_gap() -> f32 {
    LABEL_GAP
}

/// The ruler's marks over the cells `width` wide, scrolled by `scroll`, frames `frame_width` wide
/// in a scene of `fps`.
#[uniffi::export]
pub fn ruler_marks(frame_width: f32, fps: u32, scroll: f32, width: f32) -> RulerMarks {
    let fw = if frame_width.is_finite() && frame_width > 0.0 { frame_width } else { FRAME_WIDTH };
    let width = if width.is_finite() { width.max(0.0) } else { 0.0 };
    let first = frame_at(0.0, fw, scroll);
    let last = frame_at(width, fw, scroll).max(first);
    let band = fw < RULER_TICK;
    let ticks = if band { Vec::new() } else { (first..=last).collect() };
    let stride = ruler_label_stride(fw, fps).max(1);
    // the first labelled frame at or before the first in view (its number may reach into view)
    let from = first - (first - 1) % stride;
    let labels =
        (0..).map_while(|i: u32| i.checked_mul(stride)?.checked_add(from)).take_while(|&f| f <= last).collect();
    let label_room = (stride as f32 * fw - LABEL_GAP).max(0.0);
    RulerMarks { ticks, band, labels, label_room }
}

/// A drawing's cell width: its frames less a point between neighbours, at least one.
#[uniffi::export]
pub fn cell_width(length: u32, frame_width: f32) -> f32 {
    (frame_width * length.max(1) as f32 - 1.0).max(1.0)
}

/// The paper's row holds one cell over the whole clip: for a clip `length` frames long whose first
/// frame's cell starts at `first_x`, frames `frame_width` wide, the row's top at `row_top`. It ends
/// a point short of the frame after the last, as a drawing's cell does, fills the row's whole
/// height and has a cell's corners ([`CELL_RADIUS`]); the current frame's column tints it.
#[uniffi::export]
pub fn paper_cell(first_x: f32, length: u32, frame_width: f32, row_top: f32) -> Bounds {
    Bounds { x: first_x, y: row_top, width: cell_width(length, frame_width), height: TIMELINE_ROW }
}

/// A layer's row, in the Layers panel and in the timeline's layer column: a box the row's size with
/// corners this round, on the third background (which shows at its corners); its thumbnail's
/// corners.
pub const ROW_RADIUS: f32 = 4.0;
pub const THUMB_RADIUS: f32 = 4.0;

/// The current frame's column (and its tab in the ruler) runs from a point before the frame's cell
/// to a point past the gap after it. Its sides are accent lines this wide down the whole column,
/// tinted between them above and below the selected row, where a square box of the same lines is
/// the row's height.
pub const COLUMN_LINE: f32 = 2.0;

/// The current frame's column and its box on the selected row: for the frame whose cell starts at
/// `cell_x`, frames `frame_width` wide, the row's top at `row_top`.
#[uniffi::export]
pub fn current_frame_box(cell_x: f32, frame_width: f32, row_top: f32) -> Bounds {
    Bounds { x: cell_x - 1.0, y: row_top, width: frame_width + 2.0, height: TIMELINE_ROW }
}

/// A chosen drawing's marks over its cell (and each drawing selected beside it): an outline from a
/// point before the cell to two past it, the row's height, filled with the first accent round a
/// window its picture shows through (in from the outline's sides and ends by these); both edged
/// with dark lines this wide inside them, their corners this round along the lines' middles; and a
/// grip this far in from each end of the outline and down from its top, this big and round.
pub const MARK_LINE: f32 = 2.0;
pub const MARK_RADIUS: f32 = 4.0;
pub const WINDOW_INSET_X: f32 = 10.0;
pub const WINDOW_INSET_Y: f32 = 3.0;
pub const GRIP_INSET: f32 = 4.0;
pub const GRIP_TOP: f32 = 19.0;
pub const GRIP_WIDTH: f32 = 4.0;
pub const GRIP_HEIGHT: f32 = 13.0;
pub const GRIP_RADIUS: f32 = 2.0;

/// Where [`drawing_marks`] go.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DrawingMarks {
    pub outline: Bounds,
    pub window: Bounds,
    /// The left one, then the right one.
    pub grips: Vec<Bounds>,
    pub line: f32,
    pub radius: f32,
    pub grip_radius: f32,
}

/// The marks of a chosen drawing whose cell starts at `cell_x`, `cell_width` wide, in the row whose
/// top is at `row_top`.
#[uniffi::export]
pub fn drawing_marks(cell_x: f32, cell_width: f32, row_top: f32) -> DrawingMarks {
    let outline = Bounds { x: cell_x - 1.0, y: row_top, width: (cell_width + 3.0).max(0.0), height: TIMELINE_ROW };
    let window = Bounds {
        x: outline.x + WINDOW_INSET_X,
        y: row_top + WINDOW_INSET_Y,
        width: (outline.width - 2.0 * WINDOW_INSET_X).max(0.0),
        height: TIMELINE_ROW - 2.0 * WINDOW_INSET_Y,
    };
    let grip = |x: f32| Bounds { x, y: row_top + GRIP_TOP, width: GRIP_WIDTH, height: GRIP_HEIGHT };
    DrawingMarks {
        outline,
        window,
        grips: vec![grip(outline.x + GRIP_INSET), grip(outline.right() - GRIP_INSET - GRIP_WIDTH)],
        line: MARK_LINE,
        radius: MARK_RADIUS,
        grip_radius: GRIP_RADIUS,
    }
}

/// A retiming grip's handle: this wide at each end of a chosen drawing's outline (its grip mark
/// drawn [`GRIP_INSET`] into it), taking presses this much further out on both of its sides.
pub const GRIP_HANDLE: f32 = 12.0;
pub const GRIP_REACH: f32 = 6.0;

/// Where a chosen drawing's grips take a press (the start's, then the end's), for a cell at
/// `cell_x`, `cell_width` wide, in the row whose top is at `row_top`: each end's handle with
/// [`GRIP_REACH`] more on both sides, so a finger just past the drawing's end still takes it, the
/// row's height; both grown `growth` times about their middles (see
/// [`crate::interface_size::touch_growth`]: on a screen where the interface is drawn smaller than
/// the measured one, so a grip reaches as far under a finger). The end's is the one on top where
/// they meet.
#[uniffi::export]
pub fn grip_hits(cell_x: f32, cell_width: f32, row_top: f32, growth: f32) -> Vec<Bounds> {
    let outline = drawing_marks(cell_x, cell_width, row_top).outline;
    let g = if growth.is_finite() { growth.max(1.0) } else { 1.0 };
    let (w, h) = ((GRIP_HANDLE + 2.0 * GRIP_REACH) * g, TIMELINE_ROW * g);
    let middle_y = row_top + TIMELINE_ROW / 2.0;
    let hit = |x: f32| {
        let middle_x = x + GRIP_HANDLE / 2.0;
        Bounds { x: middle_x - w / 2.0, y: middle_y - h / 2.0, width: w, height: h }
    };
    vec![hit(outline.x), hit(outline.right() - GRIP_HANDLE)]
}

/// A layer's type badge: its disc is the foreground at this alpha over the row, its glyph the row's
/// text colour at this one over the disc.
pub const BADGE_DISC_ALPHA: f32 = 0.1;
pub const BADGE_GLYPH_ALPHA: f32 = 0.8;

/// A type badge's colours, `0xRRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct BadgeColours {
    pub disc: u32,
    pub glyph: u32,
}

/// A layer's type badge on a row whose ground is `ground`, in the theme Settings picks (`light`):
/// the glyph in the selected foreground on the selected row.
#[uniffi::export]
pub fn badge_colours(light: bool, ground: u32) -> BadgeColours {
    let t = theme_of(light);
    let disc = over(t.foreground, BADGE_DISC_ALPHA, ground);
    let ink = if ground == t.row_selected { t.selected_foreground } else { t.foreground };
    BadgeColours { disc, glyph: over(ink, BADGE_GLYPH_ALPHA, disc) }
}

/// The FX button's width (it shows once a layer of the scene has effects, before the onion skin).
pub const FX_WIDTH: f32 = 50.0;

/// One thing along a bar laid out by [`lay_out_bar`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BarItem {
    /// A control this wide.
    Fixed(f32),
    /// The control the bar keeps in its middle while it can, this wide.
    Middle(f32),
    /// A gap: the gaps share the room the rest leave.
    Gap,
}

/// Where a bar's things go: each one's left in order (gaps too), and the width they take together,
/// which is more than the bar's own when they don't fit (the bar then scrolls sideways).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BarLayout {
    pub xs: Vec<f32>,
    pub content: f32,
}

/// Lays `items` out along a bar `width` wide. The room the controls leave goes to the gaps: those
/// before the middle control take what puts it in the bar's middle and those after it the rest,
/// or all share it alike when that can't be done. With no room left the gaps close and the
/// controls run on past the bar's end, nothing shrinking or hiding.
pub fn lay_out_bar(width: f32, items: &[BarItem]) -> BarLayout {
    let width = if width.is_finite() { width.max(0.0) } else { 0.0 };
    // a control's width (a gap's comes later)
    let own = |item: &BarItem| match *item {
        BarItem::Fixed(w) | BarItem::Middle(w) if w.is_finite() => w.max(0.0),
        _ => 0.0,
    };
    let is_gap = |item: &&BarItem| **item == BarItem::Gap;
    let room = (width - items.iter().map(own).sum::<f32>()).max(0.0);
    let gaps = items.iter().filter(is_gap).count();
    let even = if gaps > 0 { room / gaps as f32 } else { 0.0 };
    // the gaps before the middle control take what brings its middle to the bar's, if the room
    // allows; those after it share the rest
    let split = items.iter().position(|item| matches!(item, BarItem::Middle(_))).and_then(|m| {
        let before = items.get(..m).unwrap_or_default();
        let half = items.get(m).map_or(0.0, own) / 2.0;
        let need = (width / 2.0 - before.iter().map(own).sum::<f32>() - half).max(0.0);
        let gaps_before = before.iter().filter(is_gap).count();
        let gaps_after = gaps - gaps_before;
        (need <= room).then(|| {
            let each_before = if gaps_before > 0 { need / gaps_before as f32 } else { 0.0 };
            let each_after = if gaps_after > 0 { (room - need) / gaps_after as f32 } else { 0.0 };
            (m, each_before, each_after)
        })
    });
    let mut x = 0.0;
    let mut xs = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        xs.push(x);
        x += match (item, split) {
            (BarItem::Gap, Some((m, before, _))) if i < m => before,
            (BarItem::Gap, Some((_, _, after))) => after,
            (BarItem::Gap, None) => even,
            _ => own(item),
        };
    }
    BarLayout { xs, content: x.max(width) }
}

/// The timeline header's buttons across a header `width` wide: their lefts as previous, next,
/// onion skin, loop, fast reverse, play, fast forward, scene, fps and eject, then the FX button's
/// when `fx` shows it; and the width they take (more than `width` when the header scrolls).
///
/// The scene button's width for a title `text` wide (as the interface draws it): the title and
/// [`TITLE_PAD`], at most [`SCENE_MOST`] (a longer title is cut in its middle).
#[uniffi::export]
pub fn scene_button_width(text: f32) -> f32 {
    if text.is_finite() { (text.max(0.0) + TITLE_PAD).min(SCENE_MOST) } else { SCENE_WIDTH }
}

/// On screen: previous and next; FX, onion skin and loop; the transport, play kept in the middle;
/// scene and fps; the eject at the end; a gap between each group. The scene's title is taken as
/// "Scene 1"'s (see [`timeline_header_titled`]).
#[uniffi::export]
pub fn timeline_header(width: f32, fx: bool) -> BarLayout {
    timeline_header_titled(width, fx, SCENE_WIDTH - TITLE_PAD)
}

/// As [`timeline_header`], the scene button [`scene_button_width`] for its title `scene_text` wide.
#[uniffi::export]
pub fn timeline_header_titled(width: f32, fx: bool, scene_text: f32) -> BarLayout {
    timeline_header_sided(width, fx, scene_text, false)
}

/// As [`timeline_header_titled`]; left-handed (`left_handed`) its ends change places: the eject at
/// the far left, previous and next at the far right, the groups between keeping their order (play
/// still kept in the middle). The lefts come in the same order of buttons either way.
#[uniffi::export]
pub fn timeline_header_sided(width: f32, fx: bool, scene_text: f32, left_handed: bool) -> BarLayout {
    let (items, first, eject, m) = header_items(fx, scene_text, left_handed);
    let o = usize::from(fx);
    let laid = lay_out_bar(width, &items);
    let at = |i: usize| laid.xs.get(i).copied().unwrap_or(0.0);
    // previous and next
    let (prev, next) = if left_handed { (2 + m + 1, 2 + m + 2) } else { (0, 1) };
    // the places in `items` of the buttons in the order the interfaces name them
    let mut xs: Vec<f32> = vec![at(prev), at(next)];
    xs.extend([o, 1 + o, 3 + o, 4 + o, 5 + o, 7 + o, 9 + o].map(|k| at(first + k)));
    xs.push(at(eject));
    if fx {
        xs.push(at(first));
    }
    BarLayout { xs, content: laid.content }
}

/// Whether `x` (from the header's left, the header `width` wide and laid as
/// [`timeline_header_sided`] lays it) lands on one of its buttons rather than the room between
/// them (the space between the scene's title and the rate counts as room): a press on a button is
/// the button's, never the timeline's height being dragged.
#[uniffi::export]
pub fn timeline_header_on_button(x: f32, width: f32, fx: bool, scene_text: f32, left_handed: bool) -> bool {
    let (items, first, _, _) = header_items(fx, scene_text, left_handed);
    let spacer = first + usize::from(fx) + 8;
    let laid = lay_out_bar(width, &items);
    items.iter().enumerate().any(|(i, item)| {
        let w = match item {
            BarItem::Fixed(w) | BarItem::Middle(w) => *w,
            BarItem::Gap => return false,
        };
        let left = laid.xs.get(i).copied().unwrap_or(f32::NAN);
        i != spacer && x >= left && x < left + w
    })
}

/// The timeline header's items in their order, where its middle groups begin, the eject's place
/// and how many items the middle groups hold.
fn header_items(fx: bool, scene_text: f32, left_handed: bool) -> (Vec<BarItem>, usize, usize, usize) {
    use BarItem::{Fixed, Gap, Middle};
    let b = HEADER_BUTTON;
    // the middle groups: FX, onion skin and loop; the transport; scene and fps
    let mut middle = Vec::new();
    if fx {
        middle.push(Fixed(FX_WIDTH));
    }
    middle.extend([
        Fixed(b),
        Fixed(b),
        Gap,
        Fixed(b),
        Middle(b),
        Fixed(b),
        Gap,
        Fixed(scene_button_width(scene_text)),
        Fixed(TITLES_SPACE),
        Fixed(FPS_WIDTH),
    ]);
    let m = middle.len();
    let (items, first, eject): (Vec<BarItem>, usize, usize) = if left_handed {
        // eject, gap, the middle, gap, previous and next
        let mut items = vec![Fixed(b), Gap];
        items.extend(middle);
        items.extend([Gap, Fixed(b), Fixed(b)]);
        (items, 2, 0)
    } else {
        // previous and next, gap, the middle, gap, eject
        let mut items = vec![Fixed(b), Fixed(b), Gap];
        items.extend(middle);
        items.extend([Gap, Fixed(b)]);
        (items, 3, 3 + m + 1)
    };
    (items, first, eject, m)
}

/// The bottom bar's text buttons sit at the right end, the first `from_right` in from the
/// timeline's right edge (`width` wide), past its icons, which end at `icons_end`. How far right
/// they move to stay clear of the icons when the bar is too narrow (the gap between closes first),
/// and the timeline's width with them: the bar scrolls by the difference.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct BarFit {
    pub shift: f32,
    pub content: f32,
}

#[uniffi::export]
pub fn bottom_bar_fit(width: f32, from_right: f32, icons_end: f32) -> BarFit {
    let width = if width.is_finite() { width.max(0.0) } else { 0.0 };
    let shift = (icons_end - (width - from_right)).max(0.0);
    BarFit { shift, content: width + shift }
}

/// The bottom bar's icons (magnetic, hierarchy, keyframe mode) end here, from the timeline's left;
/// with the curves button (a key picked) one button further.
pub const BAR_ICONS_END: f32 = 352.0;

/// The size and strength sliders' width for a screen `width` wide (see [`SLIDER_SHORT`]): short
/// under 586 and between the words' 744 and 792, at 0.8 of their width on a compact bar.
#[uniffi::export]
pub fn slider_width(width: f32) -> f32 {
    let short = width < SLIDER_SHORT_BELOW || (width > WIDE_SCREEN && width < SLIDER_SHORT_UNTIL);
    let full = if short { SLIDER_SHORT } else { SLIDER_WIDE };
    if roomy_bar(width) { full } else { (full * SLIDER_COMPACT_FACTOR).round() }
}

/// The fill tool's More button's width for a screen `width` wide.
#[uniffi::export]
pub fn more_width(width: f32) -> f32 {
    if roomy_bar(width) { MORE_WIDE } else { MORE_NARROW }
}

/// The colours of the theme Settings' Theme row picks (`light`: Light).
#[uniffi::export]
pub fn theme_for(light: bool) -> Theme {
    *theme_of(light)
}

/// The frame's sizes, for an interface that can't read the constants above.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct ChromeSizes {
    pub top_bar: f32,
    pub side_bar: f32,
    pub button: f32,
    pub highlight: f32,
    pub highlight_radius: f32,
    pub undo_y: f32,
    pub redo_y: f32,
    pub wide_screen: f32,
    pub slider_gap: f32,
    pub slider_thumb: f32,
    pub slider_track: f32,
    pub more_gap: f32,
    pub labels_tab: f32,
    pub labels_slider_drop: f32,
    pub labels_text_y: f32,
    pub fullscreen: f32,
    pub fullscreen_inset: f32,
    pub timeline_header: f32,
    pub timeline_ruler: f32,
    pub timeline_row: f32,
    pub timeline_bottom: f32,
    /// The header's icon buttons', scene and fps buttons' widths; where the bottom bar's icons end
    /// (see [`HEADER_BUTTON`] and the rest).
    pub header_button: f32,
    pub scene_width: f32,
    pub fps_width: f32,
    pub bar_icons_end: f32,
    pub layer_column: f32,
    pub frame_width: f32,
    pub cell_radius: f32,
    pub row_radius: f32,
    pub thumb_radius: f32,
    pub segment_label: f32,
    pub editor_menu_arrow: f32,
    pub editor_menu_arrow_half: f32,
    pub editor_menu_icon: f32,
    pub editor_menu_icon_x: f32,
    pub editor_menu_label_x: f32,
    pub editor_menu_label: f32,
    pub onion_label: f32,
    pub onion_peg_dot: f32,
    pub column_line: f32,
    pub panel_width: f32,
    pub panel_header: f32,
    pub panel_row: f32,
    pub layer_thumb: f32,
    pub layer_thumb_x: f32,
    pub layer_thumb_y: f32,
    pub layer_badge: f32,
    pub layer_badge_x: f32,
    /// The breadcrumb's place, height, rounding, label size and arrow (see [`CRUMB_X`]).
    pub crumb_x: f32,
    pub crumb_y: f32,
    pub crumb_height: f32,
    pub crumb_radius: f32,
    pub crumb_label: f32,
    pub crumb_arrow: f32,
    /// Keyframe mode's property rows (see [`KEY_ROW`] and the rest), the curves button's left
    /// and the keyframe buttons' widths.
    pub key_row: f32,
    pub key_inset: f32,
    pub key_label_x: f32,
    pub key_cross_x: f32,
    pub key_diamond: f32,
    pub curves_x: f32,
    pub add_key_width: f32,
    pub delete_key_width: f32,
    /// A notice over the canvas (see [`NOTICE_HOLD`]): how long it shows whole and fades, its
    /// middle below the top bar, its height, corners, side padding and words' size.
    pub notice_hold: f32,
    pub notice_seconds: f32,
    pub notice_y: f32,
    pub notice_height: f32,
    pub notice_radius: f32,
    pub notice_padding: f32,
    pub notice_text: f32,
    pub layer_name_x: f32,
    pub layer_name_x_bare: f32,
    pub layer_eye_x: f32,
    /// A timeline row's eye, and a row marker's side.
    pub row_eye_x: f32,
    pub marker: f32,
    pub panel_add_x: f32,
    pub clip_arrow_x: f32,
    pub clip_arrow_width: f32,
    pub clip_arrow_height: f32,
    pub clip_arrow_alpha: f32,
    pub clip_shift: f32,
    pub disclosure_x: f32,
    pub disclosure_width: f32,
    pub group_shift: f32,
    pub group_cell_alpha: f32,
    pub camera_glyph_box: f32,
    pub camera_glyph_rise: f32,
    pub menu_width: f32,
    pub menu_row: f32,
    pub menu_gap: f32,
    pub menu_pad: f32,
    pub menu_label_x: f32,
    /// Menus of words alone: their ends' padding and their labels' left.
    pub action_menu_pad: f32,
    pub action_label_x: f32,
}

/// The breadcrumb shown while a symbol is open: its top left in the editor, its height,
/// rounding and widest, its labels' size and the room round them, and its arrow's width.
pub const CRUMB_X: f32 = 60.0;
pub const CRUMB_Y: f32 = 60.0;
pub const CRUMB_HEIGHT: f32 = 38.0;
pub const CRUMB_RADIUS: f32 = 8.0;
pub const CRUMB_MAX_WIDTH: f32 = 200.0;
pub const CRUMB_LABEL: f32 = 17.0;
pub const CRUMB_SPACING: f32 = 12.0;
pub const CRUMB_ARROW: f32 = 10.0;

/// Where the breadcrumb's parts go for labels `parent` and `current` wide (as they would be
/// laid out unbounded): each label's width (cut to fit), the arrow's left, the current label's
/// left and the whole width, from its left edge. A press left of the arrow's middle goes back.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct CrumbLayout {
    pub parent_width: f32,
    pub current_width: f32,
    pub arrow_x: f32,
    pub current_x: f32,
    pub width: f32,
}

#[uniffi::export]
pub fn crumb_layout(parent: f32, current: f32) -> CrumbLayout {
    let (parent, current) = (parent.max(0.0), current.max(0.0));
    let room = CRUMB_MAX_WIDTH - 4.0 * CRUMB_SPACING - CRUMB_ARROW;
    let half = room / 2.0;
    let (p, c) = if parent + current <= room {
        (parent, current)
    } else if parent <= half {
        (parent, room - parent)
    } else if current <= half {
        (room - current, current)
    } else {
        (half, half)
    };
    let arrow_x = CRUMB_SPACING + p + CRUMB_SPACING;
    let current_x = arrow_x + CRUMB_ARROW + CRUMB_SPACING;
    CrumbLayout { parent_width: p, current_width: c, arrow_x, current_x, width: current_x + c + CRUMB_SPACING }
}

#[uniffi::export]
pub fn chrome_sizes() -> ChromeSizes {
    ChromeSizes {
        top_bar: TOP_BAR,
        side_bar: SIDE_BAR,
        button: BUTTON,
        highlight: HIGHLIGHT,
        highlight_radius: HIGHLIGHT_RADIUS,
        undo_y: UNDO_Y,
        redo_y: REDO_Y,
        wide_screen: WIDE_SCREEN,
        slider_gap: SLIDER_GAP,
        slider_thumb: SLIDER_THUMB,
        slider_track: SLIDER_TRACK,
        more_gap: MORE_GAP,
        labels_tab: LABELS_TAB,
        labels_slider_drop: LABELS_SLIDER_DROP,
        labels_text_y: LABELS_TEXT_Y,
        fullscreen: FULLSCREEN,
        fullscreen_inset: FULLSCREEN_INSET,
        timeline_header: TIMELINE_HEADER,
        timeline_ruler: TIMELINE_RULER,
        timeline_row: TIMELINE_ROW,
        timeline_bottom: TIMELINE_BOTTOM,
        header_button: HEADER_BUTTON,
        scene_width: SCENE_WIDTH,
        fps_width: FPS_WIDTH,
        bar_icons_end: BAR_ICONS_END,
        layer_column: LAYER_COLUMN,
        frame_width: FRAME_WIDTH,
        cell_radius: CELL_RADIUS,
        row_radius: ROW_RADIUS,
        thumb_radius: THUMB_RADIUS,
        segment_label: SEGMENT_LABEL,
        editor_menu_arrow: EDITOR_MENU_ARROW,
        editor_menu_arrow_half: EDITOR_MENU_ARROW_HALF,
        editor_menu_icon: EDITOR_MENU_ICON,
        editor_menu_icon_x: EDITOR_MENU_ICON_X,
        editor_menu_label_x: EDITOR_MENU_LABEL_X,
        editor_menu_label: EDITOR_MENU_LABEL,
        onion_label: ONION_LABEL,
        onion_peg_dot: ONION_PEG_DOT,
        column_line: COLUMN_LINE,
        panel_width: PANEL_WIDTH,
        panel_header: PANEL_HEADER,
        panel_row: PANEL_ROW,
        layer_thumb: LAYER_THUMB,
        layer_thumb_x: LAYER_THUMB_X,
        layer_thumb_y: LAYER_THUMB_Y,
        layer_badge: LAYER_BADGE,
        layer_badge_x: LAYER_BADGE_X,
        crumb_x: CRUMB_X,
        crumb_y: CRUMB_Y,
        crumb_height: CRUMB_HEIGHT,
        crumb_radius: CRUMB_RADIUS,
        crumb_label: CRUMB_LABEL,
        crumb_arrow: CRUMB_ARROW,
        key_row: KEY_ROW,
        key_inset: KEY_INSET,
        key_label_x: KEY_LABEL_X,
        key_cross_x: KEY_CROSS_X,
        key_diamond: KEY_DIAMOND,
        curves_x: CURVES_X,
        add_key_width: ADD_KEY_WIDTH,
        delete_key_width: DELETE_KEY_WIDTH,
        notice_hold: NOTICE_HOLD,
        notice_seconds: NOTICE_SECONDS,
        notice_y: NOTICE_Y,
        notice_height: NOTICE_HEIGHT,
        notice_radius: NOTICE_RADIUS,
        notice_padding: NOTICE_PADDING,
        notice_text: NOTICE_TEXT,
        layer_name_x: LAYER_NAME_X,
        layer_name_x_bare: LAYER_NAME_X_BARE,
        layer_eye_x: LAYER_EYE_X,
        row_eye_x: ROW_EYE_X,
        marker: MARKER,
        panel_add_x: PANEL_ADD_X,
        clip_arrow_x: CLIP_ARROW_X,
        clip_arrow_width: CLIP_ARROW_WIDTH,
        clip_arrow_height: CLIP_ARROW_HEIGHT,
        clip_arrow_alpha: CLIP_ARROW_ALPHA,
        clip_shift: CLIP_SHIFT,
        disclosure_x: DISCLOSURE_X,
        disclosure_width: DISCLOSURE_WIDTH,
        group_shift: GROUP_SHIFT,
        group_cell_alpha: GROUP_CELL_ALPHA,
        camera_glyph_box: CAMERA_GLYPH_BOX,
        camera_glyph_rise: CAMERA_GLYPH_RISE,
        menu_width: MENU_WIDTH,
        menu_row: MENU_ROW,
        menu_gap: MENU_GAP,
        menu_pad: MENU_PAD,
        menu_label_x: MENU_LABEL_X,
        action_menu_pad: ACTION_MENU_PAD,
        action_label_x: ACTION_LABEL_X,
    }
}

/// A row's quick-look marker (a locked row's padlock, a locked transparency's checkered padlock, a
/// fill reference's bucket): its icon and its left, from the row's left; [`MARKER`] square,
/// centred on the row.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct RowMarker {
    pub icon: crate::icons::Icon,
    pub x: f32,
}

/// The markers' side and the gap between them and before the eye.
pub const MARKER: f32 = 22.0;
pub const MARKER_GAP: f32 = 14.0;

/// The markers of a row (a timeline row, or a Layers panel row) whose eye is at `eye_x`: the
/// padlock when it is locked, then the checkered padlock when its transparency is locked, then the
/// bucket when it is the fill reference, then the guide's lines when it is a guide, side by side
/// before the eye.
#[uniffi::export]
pub fn row_markers(locked: bool, alpha_lock: bool, fill_reference: bool, guide: bool, eye_x: f32) -> Vec<RowMarker> {
    use crate::icons::Icon;
    let marked = [
        (locked, Icon::LockClosed),
        (alpha_lock, Icon::AlphaLock),
        (fill_reference, Icon::Fill),
        (guide, Icon::Guides),
    ];
    let icons: Vec<Icon> = marked.into_iter().filter_map(|(on, icon)| on.then_some(icon)).collect();
    let n = icons.len() as f32;
    icons
        .into_iter()
        .enumerate()
        .map(|(k, icon)| RowMarker { icon, x: eye_x - (n - k as f32) * (MARKER + MARKER_GAP) })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_timeline_pages_to_the_current_frame_once_it_leaves_the_view() {
        use super::{current_frame_box, frame_x, timeline_follow, timeline_scroll_most};
        // 80 wide frames in a grid 800 wide (ten frames), a scene of 100 frames
        let (fw, width, length) = (80.0, 800.0, 100);
        let shows = |frame: u32, scroll: f32| {
            let b = current_frame_box(frame_x(frame, fw, scroll), fw, 0.0);
            b.x + b.width > 0.0 && b.x < width
        };
        // stepped on frame by frame from the start: the grid stays put while the column shows,
        // even cut by the edge, and pages once it is wholly past it, the column at the left edge
        let mut scroll = 0.0;
        let mut pages = Vec::new();
        for frame in 1..=100 {
            let next = timeline_follow(frame, fw, scroll, width, length, false);
            if next != scroll {
                pages.push((frame, next));
            }
            scroll = next;
            assert!(shows(frame, scroll), "frame {frame} out of view at {scroll}");
        }
        // frame 11's column starts at 1 + 800 − 1 = 800: wholly past the 800 wide grid
        assert_eq!(pages.first(), Some(&(11, 800.0)));
        assert_eq!(frame_x(11, fw, 800.0) - 1.0, 0.0);
        assert_eq!(pages.len(), 9);
        // stepped back from there: frame 10's column still reaches past the left edge (its line),
        // frame 9's lies wholly before it, so the grid pages back to it, the column at the left edge
        assert_eq!(timeline_follow(10, fw, 800.0, width, length, false), 800.0);
        assert_eq!(timeline_follow(9, fw, 800.0, width, length, false), 640.0);
        // stepped back frame by frame from the end: always in view
        let mut scroll = timeline_follow(100, fw, 0.0, width, length, false);
        for frame in (1..=100).rev() {
            scroll = timeline_follow(frame, fw, scroll, width, length, false);
            assert!(shows(frame, scroll), "frame {frame} out of view at {scroll}");
        }
        // (each frame wholly before the edge is brought to it: the grid follows a frame at a time)
        assert!(scroll <= fw, "{scroll}");
        // a frame partly in view leaves the grid as it is
        assert_eq!(timeline_follow(10, fw, 750.0, width, length, false), 750.0);
        // the start button from far along: frame 1 at the left edge (the scroll's start)
        assert_eq!(timeline_follow(1, fw, 4000.0, width, length, false), 0.0);
        // the end button zoomed in: the last frame shows, the grid never past its reach
        let most = timeline_scroll_most(fw, length, width);
        let end = timeline_follow(100, fw, 0.0, width, length, false);
        assert_eq!(end, (1.0 + 99.0 * 80.0 - 1.0f32).min(most));
        assert!(shows(100, end));
        // the timeline first shown with a frame out of view: the column in the middle
        let first = timeline_follow(50, fw, 0.0, width, length, true);
        assert_eq!(first, 1.0 + 49.0 * 80.0 - 1.0 - 400.0);
        assert_eq!(frame_x(50, fw, first) - 1.0, 400.0);
        // ... and in view: left as it is; near the start never below 0
        assert_eq!(timeline_follow(3, fw, 0.0, width, length, true), 0.0);
        assert_eq!(timeline_follow(12, fw, 2000.0, width, length, true), 1.0 + 11.0 * 80.0 - 1.0 - 400.0);
        // bad numbers: the frame width falls back, the scroll stays within reach
        let odd = timeline_follow(5, f32::NAN, f32::NAN, f32::INFINITY, length, false);
        assert!(odd.is_finite() && odd >= 0.0);
        assert!(timeline_follow(u32::MAX, fw, 0.0, width, length, false) <= most);
    }

    /// A popover wider than the screen (the easing curve's, 718 wide, on a phone 500 wide) is
    /// shrunk to fit between the margins; one that fits is drawn whole, centred on its point and
    /// kept off the sides.
    #[test]
    fn a_popover_wider_than_the_screen_is_drawn_smaller_to_fit() {
        let p = popover_over_fit(250.0, 1000.0, 718.0, 321.0, 14.0, 500.0);
        assert!((p.scale - 480.0 / 718.0).abs() < 1e-5, "{p:?}");
        assert_eq!(p.left, POPOVER_MARGIN);
        assert!((p.left + 718.0 * p.scale - (500.0 - POPOVER_MARGIN)).abs() < 1e-3, "its right edge on the margin");
        assert!((p.top - (1000.0 - 321.0 * p.scale - 14.0)).abs() < 1e-3, "{p:?}");
        // a tablet: whole, centred on the point, as before
        let p = popover_over_fit(600.0, 700.0, 718.0, 321.0, 14.0, 1194.0);
        assert_eq!(p, FitPlace { left: 600.0 - 359.0, top: 700.0 - 321.0 - 14.0, scale: 1.0 });
        // near a side: kept off it
        assert_eq!(popover_over_fit(50.0, 700.0, 300.0, 100.0, 14.0, 1194.0).left, POPOVER_MARGIN);
        assert_eq!(popover_over_fit(1190.0, 700.0, 300.0, 100.0, 14.0, 1194.0).left, 1194.0 - POPOVER_MARGIN - 300.0);
        // nothing breaks on a screen with no room
        let p = popover_over_fit(0.0, 0.0, 718.0, 321.0, 14.0, 0.0);
        assert!(p.scale > 0.0 && p.scale.is_finite() && p.left.is_finite(), "{p:?}");
    }

    /// A phone on its side (GitHub #93: the easing curve's popover too big for a phone): with less
    /// room above its button than it is tall, the easing popover is drawn smaller to fit between the
    /// screen's top margin and the gap over the button, its proportions kept; a tablet's is whole.
    #[test]
    fn a_popover_taller_than_the_room_above_its_point_is_drawn_smaller_to_fit() {
        // a phone at a larger interface size: the curves button's top 300 down a screen 1100 wide
        let p = popover_over_fit(500.0, 300.0, 718.0, 321.0, 14.0, 1100.0);
        let room = 300.0 - 14.0 - POPOVER_MARGIN;
        assert!((p.scale - room / 321.0).abs() < 1e-5, "{p:?}");
        assert!((p.top - POPOVER_MARGIN).abs() < 1e-3, "its top on the margin: {p:?}");
        assert!((p.top + 321.0 * p.scale - (300.0 - 14.0)).abs() < 1e-3, "its bottom the gap over the button");
        // narrower and shorter both: the tighter of the two
        let p = popover_over_fit(250.0, 300.0, 718.0, 321.0, 14.0, 500.0);
        assert!((p.scale - (480.0_f32 / 718.0).min(room / 321.0)).abs() < 1e-5, "{p:?}");
        assert!(p.top >= POPOVER_MARGIN - 1e-3 && p.left >= POPOVER_MARGIN - 1e-3, "{p:?}");
        // room enough above: whole, as before
        assert_eq!(popover_over_fit(500.0, 700.0, 718.0, 321.0, 14.0, 1100.0).scale, 1.0);
        // bad numbers keep a usable place
        for (y, w) in [(f32::NAN, 1100.0), (0.0, 1100.0), (300.0, f32::INFINITY), (-50.0, -5.0)] {
            let p = popover_over_fit(500.0, y, 718.0, 321.0, 14.0, w);
            assert!(p.scale > 0.0 && p.scale <= 1.0, "{y} {w}: {p:?}");
        }
    }

    /// GitHub #94 (a layer renamed on a phone held upright: the name typed hidden under the
    /// keyboard): the interface moves up until the field's bottom is 6 above the keyboard; not at
    /// all for a field the keyboard leaves in sight; never down.
    #[test]
    fn the_interface_moves_up_to_keep_the_field_typed_into_above_the_keyboard() {
        // the timeline's row near the bottom of a phone 1180 tall, the keyboard's top at 700
        assert_eq!(keyboard_lift(1100.0, 700.0), 406.0);
        // a field above the keyboard less the gap: none; just inside the gap: that much
        assert_eq!(keyboard_lift(600.0, 700.0), 0.0);
        assert_eq!(keyboard_lift(694.0, 700.0), 0.0);
        assert_eq!(keyboard_lift(697.0, 700.0), 3.0);
        // no keyboard (its top at the bottom, or past it), bad numbers: none
        assert_eq!(keyboard_lift(1100.0, 1180.0), 0.0);
        assert_eq!(keyboard_lift(f32::NAN, 700.0), 0.0);
        assert_eq!(keyboard_lift(1100.0, f32::NEG_INFINITY), 0.0);
        assert!((keyboard_lift_seconds() - 0.25).abs() < 1e-6);
    }

    /// The popovers placed above a button (the onion skin's 455 × 473, the loop's, the transform
    /// hierarchy's) on a screen too short or too narrow for them: shrunk to fit within its margins,
    /// so none of the card is off the screen; one that fits is placed whole as before.
    #[test]
    fn a_popover_above_a_button_larger_than_the_screen_is_shrunk_to_fit_on_it() {
        let m = POPOVER_MARGIN;
        let inside = |p: &FitPopover, sw: f32, sh: f32| {
            let c = p.place.card;
            c.x >= m - 1e-3 && c.y >= m - 1e-3 && c.right() <= sw - m + 1e-3 && c.bottom() <= sh - m + 1e-3
        };
        // a phone on its side, 433 tall: the onion popover (473) didn't fit even moved onto its button
        let p = popover_above_fit(700.0, 260.0, 455.0, 473.0, 1155.0, 433.0);
        assert!((p.scale - 413.0 / 473.0).abs() < 1e-5, "{p:?}");
        assert!(inside(&p, 1155.0, 433.0), "{p:?}");
        assert!((p.place.card.width - 455.0 * p.scale).abs() < 1e-3 && (p.place.card.height - 413.0).abs() < 1e-3);
        // held upright and narrow: by its width
        let p = popover_above_fit(200.0, 900.0, 455.0, 473.0, 400.0, 1100.0);
        assert!((p.scale - 380.0 / 455.0).abs() < 1e-5, "{p:?}");
        assert!(inside(&p, 400.0, 1100.0), "{p:?}");
        // a tablet: whole, the same place as popover_above's
        let p = popover_above_fit(700.0, 900.0, 455.0, 473.0, 1194.0, 834.0);
        assert_eq!(p.scale, 1.0);
        assert_eq!(p.place, popover_above(700.0, 900.0, 455.0, 473.0, 1194.0, 834.0));
        // a screen of unknown height (none passed): by the width alone
        assert_eq!(popover_above_fit(700.0, 900.0, 455.0, 473.0, 1194.0, f32::INFINITY).scale, 1.0);
        // nothing breaks on a screen with no room
        let p = popover_above_fit(0.0, 0.0, 455.0, 473.0, 0.0, 0.0);
        assert!(p.scale > 0.0 && p.scale.is_finite() && p.place.card.x.is_finite(), "{p:?}");
    }
    #[test]
    fn a_list_let_go_while_moving_glides_on_and_slows_to_a_stop_as_a_scroll_view_does() {
        use super::{FLING_MOST, FLING_STOP, fling_step, fling_velocity};
        // a steady drag of 1500 units a second, sampled at 120 Hz: that speed at the release
        let times: Vec<f64> = (0..30).map(|i| f64::from(i) / 120.0).collect();
        let offsets: Vec<f32> = times.iter().map(|&t| 1500.0 * t as f32).collect();
        let v = fling_velocity(times.clone(), offsets.clone());
        assert!((v - 1500.0).abs() < 1.0, "{v}");
        // the other way: negative
        let back: Vec<f32> = offsets.iter().map(|x| -x).collect();
        assert!((fling_velocity(times.clone(), back) + 1500.0).abs() < 1.0);
        // held still for a tenth of a second before letting go: no glide
        let mut held_t = times.clone();
        let mut held_x = offsets.clone();
        let (t_end, x_end) = (held_t[29], held_x[29]);
        held_t.extend([t_end + 0.05, t_end + 0.12]);
        held_x.extend([x_end, x_end]);
        assert_eq!(fling_velocity(held_t, held_x), 0.0);
        // too short to tell, nothing, bad numbers
        assert_eq!(fling_velocity(vec![0.0], vec![3.0]), 0.0);
        assert_eq!(fling_velocity(Vec::new(), Vec::new()), 0.0);
        assert_eq!(fling_velocity(vec![0.0, 0.001], vec![0.0, 50.0]), 0.0);
        assert_eq!(fling_velocity(vec![0.0, f64::NAN, 0.05], vec![0.0, 1.0, f32::INFINITY]), 0.0);
        // a flick faster than the most starts at the most
        assert_eq!(fling_velocity(vec![0.0, 0.01], vec![0.0, 1000.0]), FLING_MOST);

        // gliding from 1500 at 60 frames a second: half a unit per unit a second all told (the
        // speed falling to 0.998 of itself each millisecond), slower each frame, stopped within 3 s
        let (mut v, mut went, mut frames, mut last_step) = (1500.0f32, 0.0f32, 0, f32::MAX);
        while v != 0.0 {
            let s = fling_step(v, 1.0 / 60.0);
            assert!(s.distance > 0.0 && s.distance < last_step, "slows: {s:?}");
            last_step = s.distance;
            went += s.distance;
            v = s.velocity;
            frames += 1;
            assert!(frames < 180, "still going after 3 s");
        }
        assert!((went - 1500.0 * 0.4995).abs() < 15.0, "{went}");
        // the frame rate doesn't change how far it goes
        let (mut v, mut far) = (1500.0f32, 0.0f32);
        while v != 0.0 {
            let s = fling_step(v, 1.0 / 120.0);
            far += s.distance;
            v = s.velocity;
        }
        assert!((far - went).abs() < 5.0, "{far} {went}");
        // too slow to glide; bad numbers; a long pause between frames taken as a tenth of a second
        assert_eq!(fling_step(FLING_STOP - 1.0, 0.016).velocity, 0.0);
        assert_eq!(fling_step(f32::NAN, 0.016), super::FlingStep { distance: 0.0, velocity: 0.0 });
        let long = fling_step(-1000.0, 5.0);
        assert!(long.distance < 0.0 && long.distance > -100.0, "{long:?}");
    }

    #[test]
    fn the_rulers_numbers_go_to_whole_seconds_on_narrow_frames_and_never_crowd() {
        use super::{DISCRETE_FRAME_WIDTH, MIN_FRAME_WIDTH, ruler_label_stride, ruler_marks};
        // every frame at 20 wide or more
        for fw in [20.0, 40.0, 80.0, 160.0] {
            assert_eq!(ruler_label_stride(fw, 24), 1, "{fw}");
        }
        // narrower: whole seconds, as many as keep the numbers 20 apart
        assert_eq!(ruler_label_stride(19.9, 24), 24);
        assert_eq!(ruler_label_stride(0.5, 24), 24);
        assert_eq!(ruler_label_stride(0.4, 24), 48);
        assert_eq!(ruler_label_stride(0.1, 24), 8 * 24);
        assert_eq!(ruler_label_stride(5.0, 1), 4);
        // bad numbers: every frame
        assert_eq!(ruler_label_stride(f32::NAN, 24), 1);
        assert_eq!(ruler_label_stride(0.0, 0), 1);
        // whatever the width, the numbers shown are at least 20 apart (or one a frame) and few
        for fps in [1, 12, 24, 30, 60, 120] {
            for fw in [MIN_FRAME_WIDTH, 0.001, 0.01, 0.1, 0.5, 1.0, 2.0, 3.3, 7.0, 12.0, 19.99, 20.0, 80.0, 160.0] {
                let stride = ruler_label_stride(fw, fps);
                // more than 10 apart, the numbers cut to the room between them
                assert!(stride == 1 || stride as f32 * fw > DISCRETE_FRAME_WIDTH / 2.0, "{fw} {fps}: {stride}");
                assert!(stride == 1 || stride.is_multiple_of(fps), "whole seconds: {fw} {fps}: {stride}");
                for scroll in [0.0, 13.0, 5000.0, 1.0e7] {
                    let m = ruler_marks(fw, fps, scroll, 1200.0);
                    assert!(m.labels.len() <= 1200 / 10 + 2, "{fw} {fps} {scroll}: {} labels", m.labels.len());
                    let gap = if m.labels.len() > 1 { (m.labels[1] - m.labels[0]) as f32 * fw } else { f32::MAX };
                    assert!(m.label_room <= gap - super::LABEL_GAP + 1e-3, "the room: {fw} {fps}");
                    assert!(m.ticks.len() <= 1200 / 2 + 2, "{fw} {fps} {scroll}: {} ticks", m.ticks.len());
                    assert!(m.labels.windows(2).all(|w| w[1] - w[0] == stride));
                    // labels on whole seconds: frame 1, 1 + fps, …
                    assert!(m.labels.iter().all(|f| (f - 1).is_multiple_of(stride)));
                }
            }
        }
    }

    #[test]
    fn the_ruler_shows_each_frames_tick_and_number_at_the_usual_width_and_a_band_when_they_run_together() {
        use super::ruler_marks;
        // 80 wide: frames 1 to 5 in 400 (each tick and number; the sixth starts at 401)
        let m = ruler_marks(80.0, 24, 0.0, 400.0);
        assert_eq!(m.ticks, (1..=5).collect::<Vec<_>>());
        assert_eq!(m.labels, (1..=5).collect::<Vec<_>>());
        assert_eq!(ruler_marks(80.0, 24, 0.0, 401.0).ticks.len(), 6);
        assert_eq!(m.label_room, 76.0);
        assert!(!m.band);
        // scrolled half a frame in, the first frame still counts (its number reaches into view)
        let m = ruler_marks(80.0, 24, 40.0, 400.0);
        assert_eq!(m.ticks.first(), Some(&1));
        // 10 wide at 24 fps: a number each second, from the second before the first in view
        let m = ruler_marks(10.0, 24, 300.0, 600.0);
        assert_eq!(m.labels, vec![25, 49, 73]);
        assert_eq!(m.label_room, 236.0);
        assert_eq!(m.ticks.len(), 61);
        // under 2 wide the 2-wide ticks run together: a band, no single ticks
        let m = ruler_marks(1.0, 24, 0.0, 600.0);
        assert!(m.band && m.ticks.is_empty());
        assert_eq!(m.labels, (0..25).map(|k| 1 + 24 * k).collect::<Vec<_>>());
        assert_eq!(m.label_room, 20.0);
        // the narrowest frames: a few labels many seconds apart, no millions of marks
        let m = ruler_marks(super::MIN_FRAME_WIDTH, 24, 0.0, 1200.0);
        assert!(m.band && m.labels.len() <= 61, "{}", m.labels.len());
    }

    #[test]
    fn the_crumb_shares_its_room_between_its_names() {
        use super::crumb_layout;
        // both fit: as wide as they are, 12 round each and the arrow between
        let l = crumb_layout(60.0, 50.0);
        assert_eq!(
            (l.parent_width, l.current_width, l.arrow_x, l.current_x, l.width),
            (60.0, 50.0, 84.0, 106.0, 168.0)
        );
        // too wide: the shorter keeps its width, or each gets half of the 142
        let l = crumb_layout(40.0, 300.0);
        assert_eq!((l.parent_width, l.current_width, l.width), (40.0, 102.0, 200.0));
        let l = crumb_layout(100.0, 100.0);
        assert_eq!((l.parent_width, l.current_width), (71.0, 71.0));
    }

    use super::*;

    #[test]
    fn a_window_too_small_holds_the_editor_in_fullscreen_until_it_grows() {
        // its shorter side under 500: a split or floating window on Android
        assert!(forced_fullscreen(800.0, 499.0, true));
        assert!(forced_fullscreen(480.0, 900.0, true));
        assert!(!forced_fullscreen(800.0, 500.0, true));
        assert!(!forced_fullscreen(1133.0, 744.0, true));
        // a phone's whole screen, which nothing can make larger, never
        assert!(!forced_fullscreen(571.0, 411.0, false));
        assert!(!forced_fullscreen(f32::NAN, 400.0, false));
        let a = forced_fullscreen_alert();
        assert!(!a.title.is_empty() && !a.message.is_empty() && a.confirm == "OK");
    }

    #[test]
    fn the_light_theme_follows_the_dark_ones_recipe_over_its_own_grounds() {
        // the foreground at the same alphas over the grounds each colour sits on: exactly in the
        // light theme, within the measuring's two levels in the dark one
        for (t, slack) in [(&DARK, 2), (&LIGHT, 0)] {
            let fg = |alpha: f32, ground: u32| over(t.foreground, alpha, ground);
            let near =
                |a: u32, b: u32| (0..3).all(|k| ((a >> (8 * k)) & 0xFF).abs_diff((b >> (8 * k)) & 0xFF) <= slack);
            for (got, want) in [
                (t.icon, fg(0.7, t.background2)),
                (t.menu_label, fg(0.8, t.background3)),
                (t.tab_text, fg(0.5, t.background3)),
                (t.sheet_label, fg(0.7, t.background3)),
                (t.secondary_label, fg(0.6, t.background3)),
                (t.quiet_label, fg(0.4, t.background3)),
                (t.search, fg(0.1, t.background3)),
                (t.outline, fg(0.2, t.background3)),
                (t.row, fg(0.05, t.background3)),
                (t.settings_separator, fg(0.1, t.settings_card)),
                (t.button, fg(0.2, t.settings_card)),
                (t.card_title, fg(0.7, t.card)),
                (t.settings_label, fg(0.7, t.settings_card)),
                (t.button_text, fg(0.9, t.button)),
            ] {
                assert!(near(got, want), "{got:06X} against {want:06X}");
            }
        }
        let l = &LIGHT;
        let fg = |alpha: f32, ground: u32| over(l.foreground, alpha, ground);
        assert_eq!(l.panel_title, fg(0.9, l.background1));
        assert_eq!(l.label, fg(0.7, l.card));
        assert_eq!(l.editor_label, fg(0.7, l.background4));
        assert_eq!(l.editor_track, over(l.slider_fill, 0.3, l.background4));
        assert_eq!(l.quiet_button, fg(0.4, l.background2));
        // a chosen tool's highlight is the accent's tint in the dark theme and the accent itself in
        // the light one; the loop's, the accent at 40 %
        assert_eq!((DARK.highlight, l.highlight), (DARK.accent3, l.accent1));
        assert_eq!(l.loop_highlight, over(l.accent1, 0.4, l.background2));
        assert_eq!(l.popover_border, fg(0.1, l.background3));
        // the property rows' labels over their rows (the foreground at 5 % over the bars)
        assert_eq!(l.key_label, fg(0.8, fg(0.05, l.background2)));
        // a section's card is white at 20 % over the panel or the sheet under it
        assert_eq!(l.card, over(0xFFFFFF, 0.2, l.background1));
        assert_eq!(l.settings_card, over(0xFFFFFF, 0.2, l.background3));
        // a slider's empty track is its colour at 30 % over what it lies on
        assert_eq!(l.slider_track, over(l.slider_fill, 0.3, l.background2));
        assert_eq!(l.card_track, over(l.slider_fill, 0.3, l.card));
        assert_eq!(l.settings_track, over(l.slider_fill, 0.3, l.settings_card));
        // the accent's shades: 100 %, 85 %, 70 % and 60 % in the light theme (100, 60, 30, 15 in
        // the dark one), over the bars or a sheet
        let near = |a: u32, b: u32| (0..3).all(|k| ((a >> (8 * k)) & 0xFF).abs_diff((b >> (8 * k)) & 0xFF) <= 2);
        assert!(near(DARK.accent2, over(DARK.accent1, 0.6, DARK.background2)));
        assert!(near(DARK.accent3, over(DARK.accent1, 0.3, DARK.background2)));
        assert_eq!(l.accent2, over(l.accent1, 0.85, l.background2));
        assert_eq!(l.row_secondary, over(l.accent1, 0.6, l.background3));
        assert_eq!(l.chosen_name, over(0xFFFFFF, 0.8, l.chosen));
        // what doesn't change: the checker, a thumb's knob in white on the dark theme only
        assert_eq!((l.checker_light, l.checker_dark), (DARK.checker_light, DARK.checker_dark));
        assert_eq!((l.dim, l.frame_shade), (64, 26));
        assert_eq!(theme_for(true), LIGHT);
        assert_eq!(theme_for(false), DARK);
        assert_eq!(over(0x123456, 2.0, 0), 0x123456);
    }

    #[test]
    fn scrolled_areas_stop_at_their_ends() {
        assert_eq!(scroll_within(30.0, 100.0, 200.0), 0.0);
        assert_eq!(scroll_within(-5.0, 300.0, 200.0), 0.0);
        assert_eq!(scroll_within(150.0, 300.0, 200.0), 100.0);
        assert_eq!(scroll_within(f32::NAN, 300.0, 200.0), 0.0);
        assert_eq!(scroll_within(10.0, f32::INFINITY, 200.0), 0.0);
        // six rows and four property rows in the 200 the cap leaves: 300 + 120 − 200
        assert_eq!(rows_scroll(1000.0, 6, 4, 200.0), 220.0);
        // the demo's four layers and the paper: the paper's row out of sight until scrolled
        assert_eq!(rows_scroll(1000.0, 5, 0, 200.0), 50.0);
        assert_eq!(rows_scroll(1000.0, 3, 0, 150.0), 0.0);
        // nine tools; the other bar down to redo (342 + 50 + 50)
        assert_eq!(tool_bar_content(9), 450.0);
        assert_eq!(other_bar_content(), 442.0);
    }

    #[test]
    fn the_timeline_grows_with_its_rows_to_a_cap() {
        assert_eq!(timeline_height(2, false), 50.0);
        // one layer and the paper: 124 + 100, as measured (889 to 1113)
        assert_eq!(timeline_height(2, true), 224.0);
        assert_eq!(timeline_height(9, true), 324.0);
        // with frame markers the ruler is 50 (the chrome 144, not 124)
        assert_eq!(timeline_height_with_markers(2, 0, true, true), 244.0);
        assert_eq!(timeline_height_with_markers(2, 0, true, false), 50.0);
        assert_eq!(
            timeline_height_with_markers(0, 0, true, true) - timeline_height_with_markers(0, 0, false, true),
            20.0
        );
    }

    #[test]
    fn frames_and_their_cells_line_up() {
        assert_eq!(frame_x(1, 80.0, 0.0), 1.0);
        assert_eq!(frame_x(3, 80.0, 40.0), 121.0);
        assert_eq!(frame_at(0.0, 80.0, 0.0), 1);
        assert_eq!(frame_at(81.5, 80.0, 0.0), 2);
        assert_eq!(frame_at(10.0, 80.0, 160.0), 3);
        assert_eq!(frame_at(-500.0, 80.0, 0.0), 1);
        assert_eq!(frame_at(5.0, f32::NAN, 0.0), 1);
        assert_eq!(cell_width(1, 80.0), 79.0);
        assert_eq!(cell_width(3, 80.0), 239.0);
    }

    /// The header's controls' widths in [`timeline_header`]'s order.
    fn header_widths(fx: bool) -> Vec<f32> {
        let b = HEADER_BUTTON;
        let mut widths = vec![b, b, b, b, b, b, b, SCENE_WIDTH, FPS_WIDTH, b];
        if fx {
            widths.push(FX_WIDTH);
        }
        widths
    }

    /// The header's controls as (left, right), left to right.
    fn header_spans(width: f32, fx: bool) -> (Vec<(f32, f32)>, f32) {
        let laid = timeline_header(width, fx);
        let mut spans: Vec<(f32, f32)> = laid.xs.iter().zip(header_widths(fx)).map(|(x, w)| (*x, x + w)).collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        (spans, laid.content)
    }

    #[test]
    fn the_header_lands_where_it_was_measured() {
        let near = |got: &[f32], want: &[(usize, f32)]| {
            for (i, x) in want {
                assert!((got[*i] - x).abs() <= 1.0, "{i}: {} vs {x}", got[*i]);
            }
        };
        // portrait (744 wide): every button as measured, play in the middle
        let portrait = timeline_header(744.0, false);
        let measured = [148.0, 198.0, 297.0, 347.0, 397.0, 496.0, 590.0, 694.0];
        near(&portrait.xs, &[(0, 0.0), (1, 50.0)]);
        near(&portrait.xs, &measured.iter().enumerate().map(|(i, x)| (i + 2, *x)).collect::<Vec<_>>());
        assert_eq!(portrait.content, 744.0);
        // landscape (1133): onion 245, loop 295, the transport 491 / 541 / 591, scene 788, fps 882,
        // eject 1083
        let landscape = timeline_header(1133.0, false);
        let measured = [245.0, 295.0, 491.0, 541.0, 591.0, 788.0, 882.0, 1083.0];
        near(&landscape.xs, &measured.iter().enumerate().map(|(i, x)| (i + 2, *x)).collect::<Vec<_>>());
        // the FX button at 123, the onion skin after it
        let fx = timeline_header(744.0, true);
        near(&fx.xs, &[(10, 123.0), (2, 174.0), (5, 347.0), (9, 694.0)]);
        assert_eq!((slider_width(744.0), slider_width(1133.0)), (165.0, 206.0));
    }

    #[test]
    fn a_press_on_the_headers_buttons_is_told_from_one_on_the_room_between_them() {
        // portrait with FX (the iPad's check): previous, next, the onion skin, play and eject are
        // buttons; between loop and rewind (285) and between the scene and the rate is room
        let laid = timeline_header_sided(744.0, true, 60.0, false);
        let on = |x: f32| timeline_header_on_button(x, 744.0, true, 60.0, false);
        assert!(on(10.0) && on(75.0) && on(laid.xs[2] + 25.0) && on(372.0) && on(720.0));
        assert!(!on(285.0));
        let scene_end = laid.xs[7] + scene_button_width(60.0);
        assert!(!on((scene_end + laid.xs[8]) / 2.0));
        // left-handed the eject is at the left
        assert!(timeline_header_on_button(10.0, 744.0, false, 60.0, true));
        assert!(!timeline_header_on_button(f32::NAN, 744.0, false, 60.0, false));
    }

    #[test]
    fn left_handed_the_headers_ends_change_places_and_play_stays_in_the_middle() {
        for (width, fx) in [(744.0, false), (1133.0, false), (744.0, true), (500.0, true)] {
            let right = timeline_header_sided(width, fx, SCENE_WIDTH - TITLE_PAD, false);
            let left = timeline_header_sided(width, fx, SCENE_WIDTH - TITLE_PAD, true);
            assert_eq!(right, timeline_header(width, fx));
            assert_eq!(left.content, right.content);
            let b = HEADER_BUTTON;
            // the eject at the far left, previous and next at the far right
            assert_eq!(left.xs[9], 0.0);
            assert!(
                (left.xs[0] - (left.content - 2.0 * b)).abs() < 1e-3 && (left.xs[1] - (left.content - b)).abs() < 1e-3
            );
            // the middle groups in their order, play where it was (the middle while there is room;
            // at 500 there is none and everything runs on)
            if width >= 744.0 {
                assert_eq!(left.xs[5], right.xs[5], "{width} {fx}");
            }
            let order = |l: &BarLayout| {
                let mut named: Vec<usize> = (2..9).collect();
                if fx {
                    named.insert(0, 10);
                }
                named.windows(2).all(|w| l.xs[w[0]] < l.xs[w[1]])
            };
            assert!(order(&left) && order(&right));
            // nothing overlaps
            let mut spans: Vec<(f32, f32)> = left.xs.iter().zip(header_widths(fx)).map(|(x, w)| (*x, x + w)).collect();
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert!(spans.windows(2).all(|w| w[0].1 <= w[1].0 + 1e-3), "{spans:?}");
        }
    }

    #[test]
    fn the_scene_button_is_as_wide_as_its_title() {
        // "Scene 1" measured 70 wide (its title 58 and 12); "Unnamed" (about 64 in our type) gets
        // the room it needs; a long title stops at 200
        assert_eq!(scene_button_width(58.0), SCENE_WIDTH);
        assert_eq!(scene_button_width(64.5), 76.5);
        assert_eq!(scene_button_width(400.0), SCENE_MOST);
        assert_eq!(scene_button_width(f32::NAN), SCENE_WIDTH);
        // the fps button and what follows move over for it: at 1133 the gaps take it up
        let short = timeline_header_titled(1133.0, false, 58.0);
        let long = timeline_header_titled(1133.0, false, 64.5);
        assert_eq!(short.xs, timeline_header(1133.0, false).xs);
        assert!((long.xs[8] - long.xs[7] - (76.5 + TITLES_SPACE)).abs() < 1e-3);
        assert_eq!(long.xs[9], short.xs[9]);
        // at 550 (the controls alone) the header grows by the difference and scrolls
        assert_eq!(timeline_header_titled(550.0, false, 64.5).content, 556.5);
    }

    #[test]
    fn the_header_fits_the_tablets_widths() {
        for width in [640.0, 800.0, 1024.0, 1280.0] {
            for fx in [false, true] {
                let (spans, content) = header_spans(width, fx);
                // nothing scrolls: every control inside the window, none over the next
                assert!((content - width).abs() < 1e-3, "{width} {fx}: {content}");
                assert!(spans.iter().all(|(l, r)| *l >= 0.0 && *r <= width + 1e-3), "{width} {fx}: {spans:?}");
                assert!(spans.windows(2).all(|p| p[0].1 <= p[1].0 + 1e-3), "{width} {fx}: {spans:?}");
                // the eject at the right end
                let eject = timeline_header(width, fx).xs[9];
                assert!((eject + HEADER_BUTTON - width).abs() < 1e-3, "{width} {fx}: eject at {eject}");
                let gaps: Vec<f32> = spans.windows(2).map(|p| p[1].0 - p[0].1).filter(|g| *g > 1e-3).collect();
                eprintln!("header {width} fx {fx}: gaps {gaps:?}");
            }
            // play in the middle while there is room for it
            let play = timeline_header(width, false).xs[5];
            assert!((play + HEADER_BUTTON / 2.0 - width / 2.0).abs() < 1e-3, "{width}: play at {play}");
        }
        // 640 with FX: the left needs more than half the header, so play sits right of the middle
        // and the gaps after it share what is left
        let xs = timeline_header(640.0, true).xs;
        assert_eq!((xs[10], xs[2], xs[5], xs[7]), (100.0, 150.0, 300.0, 420.0));
    }

    #[test]
    fn a_header_too_narrow_runs_on_and_scrolls() {
        // the controls alone take 550 (600 with FX): narrower, the gaps close and the header
        // scrolls; nothing shrinks or hides
        for (width, fx, need) in [(500.0, false, 550.0), (550.0, false, 550.0), (320.0, true, 600.0)] {
            let (spans, content) = header_spans(width, fx);
            assert_eq!(content, need, "{width} {fx}");
            assert_eq!(spans.len(), header_widths(fx).len());
            assert!(spans.windows(2).all(|p| (p[0].1 - p[1].0).abs() < 1e-3 || p[1].0 - p[0].1 == TITLES_SPACE));
            assert_eq!(spans.last().map(|s| s.1), Some(need));
        }
    }

    #[test]
    fn a_bar_shares_its_room_alike_when_it_cannot_centre() {
        use BarItem::{Fixed, Gap, Middle};
        // the middle control can't reach the middle (the gap before it would need 120, the room
        // is 100): both gaps get half
        let laid = lay_out_bar(300.0, &[Fixed(20.0), Gap, Middle(20.0), Fixed(140.0), Gap, Fixed(20.0)]);
        assert_eq!(laid.xs, vec![0.0, 20.0, 70.0, 90.0, 230.0, 280.0]);
        assert_eq!(laid.content, 300.0);
        // no middle control: alike
        let laid = lay_out_bar(100.0, &[Fixed(10.0), Gap, Fixed(10.0), Gap, Fixed(10.0)]);
        assert_eq!(laid.xs, vec![0.0, 10.0, 45.0, 55.0, 90.0]);
        // nonsense widths lay nothing out of order
        let laid = lay_out_bar(f32::NAN, &[Fixed(f32::INFINITY), Gap, Middle(-5.0)]);
        assert_eq!(laid.xs, vec![0.0, 0.0, 0.0]);
    }

    /// The landscape bar (1133 wide) as measured: the sliders 206 each, 30 apart, ending 69 from
    /// the right (Size's track from 622); the arrow's middle 48 before (574.25 measured); the
    /// labels 17 semibold; the options 100 wide at a pitch of 116 (the selection's Add chip from
    /// 516, the transform's snapping from 712, the path's from 848; the flips two 60s ending at
    /// 1064). The portrait bar (744) keeps the narrow layout.
    #[test]
    fn the_wide_bar_lays_its_options_out_as_measured() {
        let l = bar_looks(1133.0);
        assert_eq!((l.slider_width, l.slider_gap, l.more_width, l.more_gap), (206.0, 30.0, 100.0, 15.0));
        assert_eq!((l.arrow_before, l.tab_before, l.label_size, l.label_semibold), (48.0, 67.0, 17.0, true));
        let size_left = options_right(1133.0) - 2.0 * l.slider_width - l.slider_gap;
        assert_eq!(size_left, 622.0);
        assert!((size_left - l.arrow_before - 574.25).abs() < 0.5);
        assert_eq!(selection_option_lefts(1133.0), [516.0, 616.0, 732.0, 848.0, 964.0]);
        assert!(selection_option_places(1133.0).iter().all(|p| p.width == 100.0));
        let t = transform_option_places(1133.0, true, false);
        assert_eq!(
            t.iter().map(|p| (p.left, p.width)).collect::<Vec<_>>(),
            [(712.0, 100.0), (828.0, 100.0), (944.0, 60.0), (1004.0, 60.0)]
        );
        assert_eq!(path_option_lefts(1133.0), [848.0, 964.0]);
        // the fill tool's More 15 after its slider (963.8 and 949 measured)
        assert_eq!(options_right(1133.0) - l.more_width - l.more_gap, 949.0);
        // narrow: as before
        let n = bar_looks(744.0);
        assert_eq!(
            (n.slider_width, n.slider_gap, n.arrow_before, n.label_size, n.label_semibold),
            (165.0, 6.0, 21.0, 12.0, false)
        );
        assert_eq!(selection_option_lefts(744.0), [351.0, 417.0, 483.0, 549.0, 615.0]);
        assert_eq!(transform_option_lefts(744.0, true, false), [423.0, 489.0, 555.0, 615.0]);
        assert_eq!(path_option_lefts(744.0), [549.0, 615.0]);
    }

    /// A screen wider than the reference's portrait but under [`COMPACT_BAR`] (a tablet's portrait,
    /// 800): Projects, Library and Actions show, and the tool options, compact, leave Actions clear
    /// (laid out wide, the snapping chip's arrow covered Actions and the Size slider ran over it).
    #[test]
    fn a_portrait_bar_with_the_words_keeps_its_options_clear_of_actions() {
        let actions_end = wide_bar_words().last().map(|w| w.x + w.width).unwrap();
        assert_eq!(actions_end, 261.0);
        for width in [800.0, 834.0, 900.0, 999.0] {
            let l = bar_looks(width);
            assert_eq!(
                (l.option_width, l.option_gap, l.arrow_before, l.label_size),
                (60.0, 6.0, 21.0, 12.0),
                "{width}"
            );
        }
        // from 1000 on, wide (as the landscape bar); the reference's portrait 744 and below, compact
        assert_eq!(bar_looks(1000.0).option_width, 100.0);
        assert_eq!(bar_looks(744.0).option_width, 60.0);
        assert_eq!((more_width(800.0), more_width(1133.0)), (60.0, 100.0));
    }

    /// The sliders as the reference sizes them: 206 at 0.8 on a compact bar (165, measured on the
    /// iPad's portrait 744), 206 from 1000 on (its landscape 1133); 130 (104 compact) under 586
    /// and between the words' 744 and 792 (a 768 iPad's portrait; a 750 tablet's).
    #[test]
    fn the_sliders_are_short_where_the_words_crowd_the_bar_and_at_0_8_on_a_compact_one() {
        let widths =
            [500.0, 585.0, 586.0, 600.0, 744.0, 745.0, 750.0, 768.0, 791.0, 792.0, 800.0, 999.0, 1000.0, 1133.0];
        let want = [104.0, 104.0, 165.0, 165.0, 165.0, 104.0, 104.0, 104.0, 104.0, 165.0, 165.0, 165.0, 206.0, 206.0];
        assert_eq!(widths.map(slider_width), want);
    }

    /// Every tool's options in the top bar on every screen from the narrowest that shows the bar
    /// (a window under [`FORCED_FULLSCREEN_BELOW`] shows the canvas alone) to past the landscape
    /// bar, the disclosure arrow's touch box and the labels' tab before the first of them: clear of
    /// the burger, or of Actions where the words show (#80: on a 750 tablet the smudge's Liquify
    /// button ran over Library and Actions, the selection tool's Add over Actions).
    #[test]
    fn every_tools_options_stay_clear_of_the_bars_left_items_at_every_width() {
        let actions_end = wide_bar_words().last().map(|w| w.x + w.width).unwrap();
        let mut tightest = (f32::INFINITY, 0.0, "");
        for w in (FORCED_FULLSCREEN_BELOW as u32)..=1400 {
            let width = w as f32;
            let l = bar_looks(width);
            let left_items_end = if width > WIDE_SCREEN { actions_end } else { BUTTON };
            // the brush, the eraser and the smudge: Size and Strength; the smudge's Liquify (on a
            // pixel layer) and the brush's or eraser's Edit Shape (after Shape Assist) before them
            let size_left = options_right(width) - 2.0 * l.slider_width - l.slider_gap;
            let liquify = liquify_option_left(width, width);
            // the fill tool: Threshold, then More
            let fill = options_right(width) - l.more_width - l.more_gap - l.slider_width;
            let firsts = [
                ("brush", size_left),
                ("liquify or edit shape", liquify),
                ("fill", fill),
                ("transform", transform_option_places(width, true, true)[0].left),
                ("selection", selection_option_places(width)[0].left),
                ("path", path_option_lefts(width)[0]),
            ];
            // the arrow's touch box (25 wide, its middle `arrow_before` before) or the labels' tab
            let reach = (l.arrow_before + 12.5).max(l.tab_before);
            for (tool, first) in firsts {
                let room = first - reach - left_items_end;
                assert!(room >= 0.0, "{width}: the {tool}'s options from {first} reach the bar's left items");
                if room < tightest.0 {
                    tightest = (room, width, tool);
                }
            }
        }
        println!("the least room left: {:.1} at {} ({})", tightest.0, tightest.1, tightest.2);
        // 20 or more to spare everywhere, the reporter's 750 (1200 pixels across at 1.6) among them
        assert!(tightest.0 >= 20.0, "{tightest:?}");
    }

    #[test]
    fn the_bottom_bar_texts_stay_clear_of_its_icons() {
        // Add Drawing 349 in from the right (as measured at 744: at 395), Add Keyframe 307 in with
        // the curves button showing
        assert_eq!(bottom_bar_fit(744.0, 349.0, BAR_ICONS_END), BarFit { shift: 0.0, content: 744.0 });
        for width in [800.0, 1024.0, 1280.0] {
            assert_eq!(bottom_bar_fit(width, 349.0, BAR_ICONS_END).shift, 0.0);
            assert_eq!(bottom_bar_fit(width, 307.0, BAR_ICONS_END + 44.0).shift, 0.0);
        }
        // 640: the texts would start at 291, under the keyframe button: they follow the icons and
        // the bar scrolls by 61 (by 63 with the keys' buttons)
        let fit = bottom_bar_fit(640.0, 349.0, BAR_ICONS_END);
        assert_eq!(fit, BarFit { shift: 61.0, content: 701.0 });
        assert_eq!(640.0 - 349.0 + fit.shift, BAR_ICONS_END);
        assert_eq!(bottom_bar_fit(640.0, 307.0, BAR_ICONS_END + 44.0), BarFit { shift: 63.0, content: 703.0 });
        assert_eq!(bottom_bar_fit(f32::NAN, 349.0, BAR_ICONS_END).content, 701.0);
    }

    #[test]
    fn markers_sit_before_the_eye_padlock_first() {
        use crate::icons::Icon;
        assert!(row_markers(false, false, false, false, ROW_EYE_X).is_empty());
        // a guide's marker comes last, nearest the eye
        let guide = row_markers(true, false, false, true, ROW_EYE_X);
        assert_eq!(guide.iter().map(|m| m.icon).collect::<Vec<_>>(), vec![Icon::LockClosed, Icon::Guides]);
        assert_eq!(guide[1].x, row_markers(false, false, true, false, ROW_EYE_X)[0].x);
        let one = row_markers(true, false, false, false, ROW_EYE_X);
        assert_eq!(one, vec![RowMarker { icon: Icon::LockClosed, x: 132.0 }]);
        // rows in groups: 12 a level while it fits, less when the tree is deep
        assert_eq!(list_indent(2, 2, PANEL_WIDTH), 24.0);
        assert_eq!(list_indent(1, 20, PANEL_WIDTH), 5.5);
        assert_eq!(list_indent(3, 3, LAYER_COLUMN), (LAYER_COLUMN - 190.0).min(36.0));
        let both = row_markers(true, false, true, false, LAYER_EYE_X);
        assert_eq!(
            both,
            vec![RowMarker { icon: Icon::LockClosed, x: 176.0 }, RowMarker { icon: Icon::Fill, x: 212.0 }]
        );
        assert_eq!(row_markers(false, false, true, false, ROW_EYE_X)[0].x, 132.0);
        // the transparency's lock between the padlock and the bucket
        let all = row_markers(true, true, true, false, LAYER_EYE_X);
        assert_eq!(all.iter().map(|m| m.icon).collect::<Vec<_>>(), [Icon::LockClosed, Icon::AlphaLock, Icon::Fill]);
        assert_eq!(all.iter().map(|m| m.x).collect::<Vec<_>>(), [140.0, 176.0, 212.0]);
        assert_eq!(
            row_markers(false, true, false, false, ROW_EYE_X),
            vec![RowMarker { icon: Icon::AlphaLock, x: 132.0 }]
        );
    }

    #[test]
    fn the_chosen_drawing_and_the_current_frame_are_marked_as_measured() {
        // frame 1 at 80 wide: its cell from 221 (the cells' left at 220), 79 wide; the row from 969
        let x = LAYER_COLUMN + frame_x(1, 80.0, 0.0);
        assert_eq!(x, 221.0);
        // the column, its tab and the selected row's box: 220–302
        assert_eq!(current_frame_box(x, 80.0, 969.0), Bounds { x: 220.0, y: 969.0, width: 82.0, height: 50.0 });
        let m = drawing_marks(x, cell_width(1, 80.0), 969.0);
        assert_eq!(m.outline, Bounds { x: 220.0, y: 969.0, width: 82.0, height: 50.0 });
        // the window: 230–292 × 972–1016, so 58 × 40 of picture inside its 2-point line (232–290 ×
        // 974–1014)
        assert_eq!(m.window, Bounds { x: 230.0, y: 972.0, width: 62.0, height: 44.0 });
        let inside = (m.window.width - 2.0 * m.line, m.window.height - 2.0 * m.line);
        assert_eq!(inside, (58.0, 40.0));
        // the grips: 224–228 and 294–298, 988–1001
        let grip = |x: f32| Bounds { x, y: 988.0, width: 4.0, height: 13.0 };
        assert_eq!(m.grips, [grip(224.0), grip(294.0)]);
        assert_eq!((m.line, m.radius, m.grip_radius), (2.0, 4.0, 2.0));
        // a drawing over three frames: the outline from 220 to 462, the window to 452, the right
        // grip at 454
        let m = drawing_marks(x, cell_width(3, 80.0), 969.0);
        assert_eq!((m.outline.x, m.outline.right(), m.window.right(), m.grips[1].x), (220.0, 462.0, 452.0, 454.0));
        // a very narrow one: no window, never a negative one
        assert_eq!(drawing_marks(x, cell_width(1, 5.0), 0.0).window.width, 0.0);
    }

    #[test]
    fn a_grip_takes_a_press_on_its_handle_and_six_round_it_as_measured() {
        // frame 1 at 80 wide (the outline 220–302): the handles 220–232 and 290–302, each with 6 more
        // on both sides (the reference's handles take presses on themselves inset by −6 across)
        let x = LAYER_COLUMN + frame_x(1, 80.0, 0.0);
        let hits = grip_hits(x, cell_width(1, 80.0), 969.0, 1.0);
        let hit = |x: f32| Bounds { x, y: 969.0, width: 24.0, height: TIMELINE_ROW };
        assert_eq!(hits, [hit(214.0), hit(284.0)]);
        // the end's reaches 6 past the outline's end: a finger just after the drawing takes it
        assert_eq!(hits[1].right(), drawing_marks(x, cell_width(1, 80.0), 969.0).outline.right() + 6.0);
        // each grip mark sits inside its handle
        for (h, g) in hits.iter().zip(drawing_marks(x, cell_width(1, 80.0), 969.0).grips) {
            assert!(g.x >= h.x + GRIP_REACH && g.right() <= h.right() - GRIP_REACH);
        }
    }

    #[test]
    fn the_paper_is_one_rounded_cell_the_rows_height_over_the_clip() {
        // a new project (one frame), the paper's row from 1019: 221–300 × 1019–1069, the whole row
        // (the capture's 442–600 × 2038–2138 pixels), its corners 4 (8 pixels by a circle's fit)
        let x = LAYER_COLUMN + frame_x(1, 80.0, 0.0);
        let one = paper_cell(x, 1, 80.0, 1019.0);
        assert_eq!(one, Bounds { x: 221.0, y: 1019.0, width: 79.0, height: 50.0 });
        assert_eq!(one.height, TIMELINE_ROW);
        assert_eq!(CELL_RADIUS, 4.0);
        // in the current frame's column (220–302): its left end under the left side, its right end
        // where the right side starts (the capture's 600)
        let col = current_frame_box(x, 80.0, 1019.0);
        assert!(one.x > col.x && one.x < col.x + COLUMN_LINE);
        assert_eq!(one.right(), col.right() - COLUMN_LINE);
        // three frames: to 460, a point short of frame 4's cell (461)
        let three = paper_cell(x, 3, 80.0, 1019.0);
        assert_eq!((three.x, three.right()), (221.0, 460.0));
        assert_eq!(three.right() + 1.0, LAYER_COLUMN + frame_x(4, 80.0, 0.0));
        // scrolled, it moves with the cells; a drawing's cell over the same frames is as wide
        let scrolled = paper_cell(LAYER_COLUMN + frame_x(1, 80.0, 50.0), 3, 80.0, 0.0);
        assert_eq!((scrolled.x, scrolled.width), (171.0, cell_width(3, 80.0)));
        // the layer rows' boxes and thumbnails: corners 4 on the third background
        assert_eq!((ROW_RADIUS, THUMB_RADIUS), (4.0, 4.0));
        let sizes = chrome_sizes();
        assert_eq!((sizes.row_radius, sizes.thumb_radius), (4.0, 4.0));
    }

    #[test]
    fn the_layers_panels_menus_open_where_they_fit_as_measured_and_stay_on_the_screen() {
        let (w, h) = (744.0, 1133.0);
        let b = |x, y, width, height| Bounds { x, y, width, height };
        let menu = |rows: f32| 2.0 * MENU_PAD + rows * MENU_ROW;
        for left_handed in [false, true] {
            let panel = crate::appearance::editor_sides(w, left_handed).panel_x;
            // the "+": beside the button (no room below it on the right: it would pass the margin),
            // pointing right; left-handed under it, pointing up (the first way that fits)
            let add = b(panel + PANEL_ADD_X, TOP_BAR, BUTTON, BUTTON);
            let m = panel_menu(PanelMenuKind::Add, add, menu(2.0), w, h, left_handed);
            if left_handed {
                assert_eq!(m.arrow, ArrowPoints::Up);
                assert_eq!(m.card, b(add.x + 25.0 - 110.0, add.bottom() + POPOVER_ARROW, ADD_MENU_WIDTH, 92.0));
                assert_eq!((m.tip_x, m.tip_y), (add.x + 25.0, m.card.y - 13.0));
            } else {
                assert_eq!(m.arrow, ArrowPoints::Right);
                assert_eq!(m.card, b(add.x - POPOVER_ARROW - ADD_MENU_WIDTH, 75.0 - 46.0, ADD_MENU_WIDTH, 92.0));
                assert_eq!((m.tip_x, m.tip_y), (m.card.right() + 13.0, 75.0));
            }
            // a layer's actions: left of its row, as measured (x 150 to 380 in portrait); right of it
            // left-handed
            let row = b(panel, 400.0, PANEL_WIDTH, PANEL_ROW);
            let m = panel_menu(PanelMenuKind::Layer, row, menu(5.0), w, h, left_handed);
            match left_handed {
                false => assert_eq!((m.card.x, m.card.right(), m.arrow), (150.0, 380.0, ArrowPoints::Right)),
                true => assert_eq!((m.card.x, m.arrow), (row.right() + POPOVER_ARROW, ArrowPoints::Left)),
            }
            // Paste: left of the tap, else right of it
            let tap = |x| b(x, 600.0, 0.0, 0.0);
            let m = panel_menu(PanelMenuKind::Paste, tap(500.0), menu(1.0), w, h, left_handed);
            assert_eq!((m.card.right(), m.arrow), (486.0, ArrowPoints::Right));
            let m = panel_menu(PanelMenuKind::Paste, tap(150.0), menu(1.0), w, h, left_handed);
            assert_eq!((m.card.x, m.arrow), (164.0, ArrowPoints::Left));
        }
        // every menu on every screen and either hand: within the margins
        for (w, h) in [(640.0, 480.0), (1024.0, 600.0), (1440.0, 900.0), (2560.0, 1440.0)] {
            for left_handed in [false, true] {
                let panel = crate::appearance::editor_sides(w, left_handed).panel_x;
                for y in [0.0, 30.0, h / 2.0, h - 5.0, h + 100.0] {
                    for (kind, source) in [
                        (PanelMenuKind::Add, b(panel + PANEL_ADD_X, TOP_BAR, BUTTON, BUTTON)),
                        (PanelMenuKind::Layer, b(panel, y - 25.0, PANEL_WIDTH, PANEL_ROW)),
                        (PanelMenuKind::Paste, b(panel + 100.0, y, 0.0, 0.0)),
                    ] {
                        let m = panel_menu(kind, source, 300.0, w, h, left_handed);
                        let c = m.card;
                        assert!(
                            c.x >= POPOVER_MARGIN && c.right() <= w - POPOVER_MARGIN,
                            "{w} {left_handed} {kind:?}: {c:?}"
                        );
                        assert!(c.y >= POPOVER_MARGIN && c.bottom() <= h - POPOVER_MARGIN, "{h} {kind:?}: {c:?}");
                    }
                }
            }
        }
        // the source under the card (a card taller than the screen pushed onto it): no arrow
        let m = place_popover(b(300.0, 50.0, 10.0, 10.0), 200.0, 2000.0, (744.0, 1133.0), &[ArrowPoints::Up]);
        assert_eq!((m.arrow, m.card.y), (ArrowPoints::Nowhere, POPOVER_MARGIN));
    }

    /// A row's menu opens right of its header, its middle on the row's, and stays on a short window
    /// (its first row, Rename, on it), as a cell's menu does above its cell: never past the window's
    /// top, where a menu over the timeline's bottom row ran off a short desktop window, nor past its
    /// bottom, where a menu taller than the window ran off out of reach (its card fits the window
    /// now, its rows scrolling in it).
    #[test]
    fn timeline_menus_open_beside_the_row_or_above_the_cell_and_stay_on_a_short_window() {
        let b = |x, y, w, h| Bounds { x, y, width: w, height: h };
        // the row menu's fourteen items in six groups
        let height = 2.0 * MENU_PAD + 14.0 * MENU_ROW + 5.0 * (2.0 * MENU_GAP + 1.0);
        assert_eq!(height, 593.0);
        // a tall window: right of the header, the arrow pointing left at its middle
        let header = b(0.0, 700.0, LAYER_COLUMN, TIMELINE_ROW);
        let m = timeline_menu(TimelineMenuKind::Row, header, MENU_WIDTH, height, 1440.0, 1000.0);
        assert_eq!(m.arrow, ArrowPoints::Left);
        assert_eq!(m.card, b(LAYER_COLUMN + POPOVER_ARROW, 1000.0 - POPOVER_MARGIN - height, MENU_WIDTH, height));
        assert_eq!((m.tip_x, m.tip_y), (LAYER_COLUMN + 1.0, 725.0));
        // the header's cell taller (keyframe mode's property lines under it): its first 50 count
        let tall = b(0.0, 300.0, LAYER_COLUMN, 200.0);
        let m = timeline_menu(TimelineMenuKind::Row, tall, MENU_WIDTH, 100.0, 1440.0, 1000.0);
        assert_eq!((m.card.y, m.tip_y), (325.0 - 50.0, 325.0));
        // a short window (570 high, its bottom row at 520), shorter than the menu: the card between
        // its margins, the arrow still pointing at the row
        let m =
            timeline_menu(TimelineMenuKind::Row, b(0.0, 520.0, LAYER_COLUMN, 50.0), MENU_WIDTH, height, 900.0, 570.0);
        assert_eq!((m.card.y, m.card.height, m.arrow), (POPOVER_MARGIN, 550.0, ArrowPoints::Left));
        assert_eq!((m.card.x, m.tip_y), (LAYER_COLUMN + POPOVER_ARROW, 545.0));
        // a menu that fits keeps its height
        let fits = 2.0 * MENU_PAD + 13.0 * MENU_ROW + 5.0 * (2.0 * MENU_GAP + 1.0);
        let m = timeline_menu(TimelineMenuKind::Row, b(0.0, 520.0, LAYER_COLUMN, 50.0), MENU_WIDTH, fits, 900.0, 600.0);
        assert_eq!((m.card.y, m.card.height), (600.0 - POPOVER_MARGIN - fits, fits));
        // a cell's menu above it, moved down over it when there's no room above (no arrow then)
        let cell = b(400.0, 520.0, 80.0, 50.0);
        let m = timeline_menu(TimelineMenuKind::Cell, cell, MENU_WIDTH, 300.0, 900.0, 900.0);
        assert_eq!((m.card.y, m.card.x, m.arrow), (520.0 - POPOVER_ARROW - 300.0, 440.0 - 115.0, ArrowPoints::Down));
        let m = timeline_menu(TimelineMenuKind::Cell, cell, MENU_WIDTH, height, 900.0, 570.0);
        assert_eq!((m.card.y, m.arrow), (POPOVER_MARGIN, ArrowPoints::Nowhere));
        // a menu over a point: above it while it fits, else on the window
        let m = popover_above(300.0, 600.0, 230.0, 200.0, 1000.0, 800.0);
        assert_eq!(
            (m.card, m.arrow, m.tip_x, m.tip_y),
            (b(185.0, 386.0, 230.0, 200.0), ArrowPoints::Down, 300.0, 599.0)
        );
        let m = popover_above(300.0, 300.0, 230.0, 555.0, 1000.0, 570.0);
        assert_eq!((m.card.y, m.arrow), (POPOVER_MARGIN, ArrowPoints::Nowhere));
        // every place on every window: within the margins, whether the menu fits or not
        for (w, h) in [(640.0, 480.0), (900.0, 600.0), (1440.0, 900.0)] {
            for y in [0.0, 100.0, h / 2.0, h - 50.0, h + 20.0] {
                for kind in [TimelineMenuKind::Row, TimelineMenuKind::Cell] {
                    for menu in [400.0, 2000.0] {
                        let m = timeline_menu(kind, b(0.0, y, LAYER_COLUMN, 50.0), MENU_WIDTH, menu, w, h);
                        let c = m.card;
                        let at = format!("{w}x{h} {y} {kind:?} {menu}: {c:?}");
                        assert!(c.y >= POPOVER_MARGIN && c.bottom() <= h - POPOVER_MARGIN, "{at}");
                        assert!(c.x >= POPOVER_MARGIN && c.right() <= w - POPOVER_MARGIN, "{at}");
                        assert_eq!(c.height, menu.min(h - 2.0 * POPOVER_MARGIN), "{at}");
                    }
                }
            }
        }
    }

    /// The brush library, Liquify and Add Shape open beside the tool bar on the side they show on:
    /// right of it as measured (the card 74 in), and left of it when the bar is at the screen's right
    /// (left-handed), mirrored, wholly on the screen either way.
    #[test]
    fn a_tools_popover_opens_beside_the_tool_bar_on_the_side_it_shows_on() {
        let library = crate::brush_api::brush_sizes();
        let shapes = crate::path_api::shape_popover_looks();
        let popovers = [
            (ToolPopover::BrushLibrary, library.library_width, TOOL_POPOVER_TIP_GAP),
            (ToolPopover::Liquify, LIQUIFY_WIDTH, TOOL_POPOVER_TIP_GAP),
            (ToolPopover::AddMesh, MESH_POPOVER_WIDTH, TOOL_POPOVER_TIP_GAP),
            (ToolPopover::AddShape, shapes.width, shapes.arrow_gap),
        ];
        assert_eq!((library.library_arrow_depth, shapes.arrow_depth), (12.5, 12.5));
        for w in [744.0, 1024.0, 1133.0, 1440.0, 2560.0] {
            for (kind, width, gap) in popovers {
                let right = tool_popover_place(kind, w, false);
                assert_eq!(right, BesidePlace { left: 74.0, tip_x: SIDE_BAR + gap, arrow_right: false }, "{kind:?}");
                let left = tool_popover_place(kind, w, true);
                let bar = w - SIDE_BAR;
                let want = BesidePlace { left: bar - 24.0 - width, tip_x: bar - gap, arrow_right: true };
                assert_eq!(left, want, "{kind:?} on {w}");
                assert_eq!(left.left + width, w - right.left, "{kind:?}: mirrored on {w}");
                assert!(left.left >= POPOVER_MARGIN && left.left + width <= bar, "{kind:?} on {w}: {left:?}");
            }
        }
        // the side showing more of the card wins, the right on equals; within the margins given
        let p = beside_source(300.0, 350.0, 10.0, 5.0, 200.0, 1000.0, 10.0);
        assert_eq!(p, BesidePlace { left: 365.0, tip_x: 360.0, arrow_right: false });
        let p = beside_source(800.0, 850.0, 10.0, 5.0, 200.0, 1000.0, 10.0);
        assert_eq!(p, BesidePlace { left: 585.0, tip_x: 790.0, arrow_right: true });
        let p = beside_source(400.0, 600.0, 0.0, 0.0, 500.0, 1000.0, 0.0);
        assert!(!p.arrow_right, "equal: the right side");
        assert!(!beside_source(10.0, 60.0, 0.0, 0.0, 50.0, f32::NAN, 0.0).arrow_right);
    }

    #[test]
    fn a_menu_of_words_beside_a_row_sits_right_of_it_on_its_middle() {
        // the easing kinds' menu: the chosen row's right edge at 148; three rows on a row whose
        // middle is 830 (card 162.5–362.5 × 765.5–894.5), one on a row at 801 (774.5–827.5)
        assert_eq!(side_menu_card(148.0, 830.0, 200.0, 3), Bounds { x: 162.5, y: 765.5, width: 200.0, height: 129.0 });
        assert_eq!(side_menu_card(148.0, 801.0, 200.0, 1), Bounds { x: 162.5, y: 774.5, width: 200.0, height: 53.0 });
        // the labels 17.5 in, no room for an icon
        let s = chrome_sizes();
        assert_eq!((s.action_menu_pad, s.action_label_x, s.menu_row), (7.5, 17.5, 38.0));
    }

    #[test]
    fn the_editor_menu_hangs_under_its_button_with_an_icon_on_each_row() {
        use crate::icons::Icon;
        // portrait: under the burger (its middle 25, the bar's bottom 50), kept 10 from the left:
        // the capture's card 10–210 × 64–487 (94–517 with the status bar's 30), its arrow's tip at
        // 25, 50; ten rows in four groups
        let rows = editor_menu(false);
        assert_eq!(rows.len(), 10);
        assert_eq!(rows.iter().map(|r| r.group).collect::<Vec<_>>(), [0, 0, 1, 1, 1, 2, 2, 3, 3, 3]);
        assert_eq!((rows[0].label.as_str(), rows[0].icon), ("Projects", Icon::ActionGroup));
        assert_eq!((rows[4].label.as_str(), rows[4].icon), ("Help", Icon::Help));
        assert_eq!((rows[7].icon, rows[8].icon, rows[9].icon), (Icon::Guides, Icon::Ruler, Icon::Properties));
        let card = editor_menu_card(25.0, 50.0, 744.0, false);
        assert_eq!(card, Bounds { x: 10.0, y: 64.0, width: 200.0, height: 423.0 });
        assert_eq!(card.bottom(), 487.0);
        // wide: the Actions menu under its word (middle 227.5) without Projects and Library: the
        // capture's card 128–327 × 64–401.5
        let actions = editor_menu(true);
        assert_eq!(actions.len(), 8);
        assert_eq!((actions[0].label.as_str(), actions[0].group), ("Export", 0));
        let card = editor_menu_card(227.5, 50.0, 1133.0, true);
        assert_eq!(card, Bounds { x: 127.5, y: 64.0, width: 200.0, height: 338.0 });
        // kept on a narrow screen
        assert_eq!(editor_menu_card(700.0, 50.0, 744.0, false).right(), 734.0);
        // each icon's middle 27 in, as measured on every row; labels 53.5 in
        assert_eq!((EDITOR_MENU_ICON_X, EDITOR_MENU_LABEL_X), (27.0, 53.5));
        // the icons' ink in their boxes against the capture's, in points: each of our drawings stays
        // inside the measured box and fills it across or down (our own drawings keep their own
        // proportions)
        let measured = [(22.0, 18.0), (22.0, 18.0), (17.0, 22.0), (22.0, 22.0), (22.0, 22.0)];
        let measured =
            measured.into_iter().chain([(20.0, 20.0), (20.0, 20.0), (21.0, 21.0), (22.0, 22.0), (21.0, 18.0)]);
        for (row, (w, h)) in rows.iter().zip(measured) {
            let [x0, y0, x1, y1] = crate::icons::icon_ink(row.icon);
            let k = row.icon_box / 50.0;
            let (iw, ih) = ((x1 - x0) * k, (y1 - y0) * k);
            assert!(iw <= w + 0.05 && ih <= h + 0.05, "{}: {iw} x {ih}, measured {w} x {h}", row.label);
            assert!(iw >= w - 0.05 || ih >= h - 0.05, "{}: {iw} x {ih}, measured {w} x {h}", row.label);
        }
        // the wide bar's words: Actions' middle where the capture's menu points
        let words = wide_bar_words();
        assert_eq!(words.iter().map(|w| w.label.as_str()).collect::<Vec<_>>(), ["Projects", "Library", "Actions"]);
        let actions = &words[2];
        assert_eq!(actions.x + actions.width / 2.0, 227.5);
    }

    #[test]
    fn every_segmented_control_labels_its_choices_alike() {
        // the reference's segment labels measure 9–9.5 capitals (13 points of its face), the same in
        // the Properties panel's tabs, the onion skin's and the loop's popovers; ours were 16 (11.6
        // capitals): now all at the New Project sheet's and the Library's 13.25
        assert_eq!(SEGMENT_LABEL, 13.25);
        assert_eq!(SEGMENT_LABEL, crate::projects::SEGMENT_TEXT_SIZE);
        assert_eq!(chrome_sizes().segment_label, SEGMENT_LABEL);
        let capitals = SEGMENT_LABEL * 0.727;
        assert!((9.0..=9.75).contains(&capitals), "{capitals}");
        // the onion skin's grey labels: 16 before, now 13
        assert_eq!((ONION_LABEL, chrome_sizes().onion_label), (13.0, 13.0));
        // the out-of-pegs buttons' dot: 14 points of #505050 on the dark theme
        assert_eq!((chrome_sizes().onion_peg_dot, theme_of(false).peg_dot), (14.0, 0x505050));
    }

    #[test]
    fn a_type_badge_is_the_foreground_over_its_row() {
        let near = |a: u32, b: u32| (0..3).all(|k| ((a >> (8 * k)) & 0xFF).abs_diff((b >> (8 * k)) & 0xFF) <= 1);
        // dark, an unselected row (#2D2D2D): the disc #404040 and the glyph #CBCBCB, as measured
        let b = badge_colours(false, DARK.row);
        assert_eq!((b.disc, b.glyph), (0x404040, 0xCBCBCB));
        assert_eq!(b.disc, DARK.badge);
        // the selected row (#3F5257): the capture's #506167 disc and #CED2D3 glyph, within a level
        let s = badge_colours(false, DARK.row_selected);
        assert!(near(s.disc, 0x506167) && near(s.glyph, 0xCED2D3), "{:06X} {:06X}", s.disc, s.glyph);
        // light: the effect rows' #D3D3D3 gives the measured #C1C1C1 disc and #404040 glyph; the
        // selected row a white glyph's
        let l = badge_colours(true, 0xD3D3D3);
        assert_eq!((l.disc, l.glyph), (0xC1C1C1, 0x404040));
        assert_eq!(badge_colours(true, LIGHT.row).disc, LIGHT.badge);
        let ls = badge_colours(true, LIGHT.row_selected);
        assert_eq!(ls.glyph, over(LIGHT.selected_foreground, 0.8, ls.disc));
    }

    #[test]
    fn a_notice_shows_whole_then_fades_easing_in_and_out() {
        let close = |a: f32, b: f32| (a - b).abs() < 0.01;
        // whole while held (an undo's and the others' alike)
        for t in [0.0, 0.25, NOTICE_HOLD] {
            assert!(close(notice_alpha(t, STEP_NOTICE_FADE), 1.0));
            assert!(close(notice_alpha(t, NOTICE_SECONDS), 1.0));
        }
        // halfway through its fade, half there; slow at both ends
        assert!(close(notice_alpha(NOTICE_HOLD + 0.25, STEP_NOTICE_FADE), 0.5));
        assert!(close(notice_alpha(NOTICE_HOLD + 1.0, NOTICE_SECONDS), 0.5));
        assert!(notice_alpha(NOTICE_HOLD + 0.05, STEP_NOTICE_FADE) > 0.97);
        assert!(notice_alpha(NOTICE_HOLD + 0.45, STEP_NOTICE_FADE) < 0.03);
        // gone after hold and fade: an undo's at 1 s, the others' at 2.5 s
        assert_eq!(notice_alpha(1.0, STEP_NOTICE_FADE), 0.0);
        assert!(notice_alpha(1.0, NOTICE_SECONDS) > 0.85);
        assert_eq!(notice_alpha(2.5, NOTICE_SECONDS), 0.0);
        assert_eq!(notice_alpha(f32::NAN, NOTICE_SECONDS), 1.0);
        assert_eq!(notice_ease(), vec![0.42, 0.0, 0.58, 1.0]);
        // the words' line (20 high) 15 below the top bar, the box 5 round it: 10 below, 30 high
        let (line_top, line) = (15.0, 20.0);
        assert_eq!(NOTICE_Y, line_top + line / 2.0);
        assert_eq!(NOTICE_HEIGHT, line + 2.0 * 5.0);
        assert_eq!(NOTICE_Y - NOTICE_HEIGHT / 2.0, 10.0);
    }
}
